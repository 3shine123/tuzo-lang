//! Shared C aggregate layout (`tuir_spec.md` §8.20, C3d).
//!
//! One engine answers every layout question in the pipeline: builder
//! (`sizeof`/`offsetof`/initializer padding), verifier, and the LLVM backend.
//! The rules are the clang Itanium/LP64 ones the C3d acceptance tests compare
//! against; consumers must not re-derive offsets from field order.

use crate::{Module, Type, TypeId};

/// C data model parameters that affect aggregate layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DataModel {
    /// `long double` size and alignment: 8 on Darwin arm64, 16 on x86_64 and Linux AArch64.
    pub long_double_size: u64,
    pub aapcs64: bool,
    pub long_double_x87: bool,
}

impl DataModel {
    pub const X86_64: Self = Self {
        long_double_size: 16,
        aapcs64: false,
        long_double_x87: false,
    };
    pub const X86_64_LINUX: Self = Self {
        long_double_x87: true,
        ..Self::X86_64
    };
    pub const AARCH64: Self = Self {
        long_double_size: 8,
        aapcs64: false,
        long_double_x87: false,
    };
    pub const AARCH64_LINUX: Self = Self::AARCH64_ELF;
    pub const AARCH64_ELF: Self = Self {
        long_double_size: 16,
        aapcs64: true,
        long_double_x87: false,
    };

    /// The model of the host the compiler runs on, which is also the target the
    /// C3d clang differential compares against.
    pub fn host() -> Self {
        if cfg!(all(target_arch = "aarch64", target_os = "linux")) {
            Self::AARCH64_LINUX
        } else if cfg!(all(target_arch = "x86_64", target_os = "linux")) {
            Self::X86_64_LINUX
        } else if cfg!(target_arch = "aarch64") {
            Self::AARCH64
        } else {
            Self::X86_64
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldLayout {
    /// Byte offset of the field, or of the byte holding a bit-field's first bit.
    pub offset: u64,
    /// Bit index (0-7) of a bit-field's first bit inside that byte.
    pub bit_offset: u32,
    pub bit_width: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    pub fields: Vec<FieldLayout>,
}

fn round_up(value: u64, align: u64) -> u64 {
    debug_assert!(align.is_power_of_two());
    (value + align - 1) & !(align - 1)
}

/// Byte size and alignment of a complete object type, or `None` when the type
/// has none (incomplete or a function).
pub fn type_size_align(module: &Module, ty: TypeId, model: DataModel) -> Option<(u64, u64)> {
    Some(match module.types.get(ty)? {
        Type::Bool | Type::I8 | Type::CChar | Type::CSChar | Type::CUChar => (1, 1),
        Type::CShort | Type::CUShort => (2, 2),
        Type::I32 | Type::CInt | Type::CUInt | Type::CFloat => (4, 4),
        Type::I64
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong
        | Type::CDouble
        | Type::Nullptr
        | Type::Pointer(_)
        | Type::Function(_)
        | Type::Block(_) => (8, 8),
        Type::CLongDouble => (model.long_double_size, model.long_double_size),
        Type::Complex(element) => {
            if !module.types.get(*element)?.is_float() {
                return None;
            }
            let (size, align) = type_size_align(module, *element, model)?;
            (size * 2, align)
        }
        Type::BitInt { bits, .. } => {
            let size = u64::from(bits.div_ceil(8)).next_power_of_two();
            (size, size)
        }
        Type::Array { element, length } => {
            let (element_size, element_align) = type_size_align(module, *element, model)?;
            (element_size.checked_mul(*length)?, element_align)
        }
        Type::Struct { .. } => {
            let layout = aggregate_layout(module, ty, model)?;
            (layout.size, layout.align)
        }
        Type::VaList => if model.aapcs64 { (32, 8) } else { (8, 8) },
        // An `_Atomic T` object has the size and natural alignment of `T` on
        // this target (C11 7.17.1); it never differs from the plain type here.
        Type::Atomic(inner) => return type_size_align(module, *inner, model),
        Type::Void | Type::Opaque(_) => return None,
    })
}

/// Layout of a struct/union type. Anonymous members are ordinary nested
/// aggregates: their own layout is complete and the enclosing aggregate embeds
/// them whole.
pub fn aggregate_layout(module: &Module, ty: TypeId, model: DataModel) -> Option<Layout> {
    let Type::Struct {
        is_union,
        packed,
        align: struct_align,
        fields,
        ..
    } = module.types.get(ty)?
    else {
        return None;
    };
    let packed = *packed;
    if *is_union {
        union_layout(module, fields, packed, *struct_align, model)
    } else {
        struct_layout(module, fields, packed, *struct_align, model)
    }
}

fn struct_layout(
    module: &Module,
    fields: &[crate::StructField],
    packed: bool,
    struct_align: Option<u64>,
    model: DataModel,
) -> Option<Layout> {
    let mut bit_pos: u64 = 0;
    let mut align: u64 = 1;
    let mut out = Vec::with_capacity(fields.len());

    for field in fields {
        let (field_size, natural_align) = type_size_align(module, field.ty, model)?;
        let mut field_align = if packed { 1 } else { natural_align };
        if let Some(explicit) = field.align {
            field_align = field_align.max(explicit);
        }
        if field.bit_width != Some(0) {
            align = align.max(field_align);
        }

        match field.bit_width {
            Some(0) => {
                // Clang RecordLayoutBuilder.cpp LayoutBitField: packing does not lower the zero-width boundary.
                let boundary = natural_align.max(field_align);
                if model.aapcs64 {
                    align = align.max(boundary);
                }
                bit_pos = round_up(bit_pos, boundary * 8);
                out.push(FieldLayout {
                    offset: bit_pos / 8,
                    bit_offset: 0,
                    bit_width: Some(0),
                });
            }
            Some(width) => {
                let unit_bits = if packed { 8 } else { field_size * 8 };
                let mut start = bit_pos;
                if let Some(explicit) = field.align {
                    start = round_up(start, explicit * 8);
                }
                if !packed {
                    let used = start % unit_bits;
                    if used != 0 && used + width > unit_bits {
                        start += unit_bits - used;
                    }
                }
                out.push(FieldLayout {
                    offset: start / 8,
                    bit_offset: (start % 8) as u32,
                    bit_width: Some(width as u32),
                });
                bit_pos = start + width;
            }
            None => {
                let offset = round_up(bit_pos, field_align * 8) / 8;
                out.push(FieldLayout {
                    offset,
                    bit_offset: 0,
                    bit_width: None,
                });
                bit_pos = (offset + field_size) * 8;
            }
        }
    }

    let final_align = align.max(struct_align.unwrap_or(1));
    Some(Layout {
        size: round_up(bit_pos, final_align * 8) / 8,
        align: final_align,
        fields: out,
    })
}

fn union_layout(
    module: &Module,
    fields: &[crate::StructField],
    packed: bool,
    struct_align: Option<u64>,
    model: DataModel,
) -> Option<Layout> {
    let mut size: u64 = 0;
    let mut align: u64 = 1;
    let mut out = Vec::with_capacity(fields.len());

    for field in fields {
        let (field_size, natural_align) = type_size_align(module, field.ty, model)?;
        let mut field_align = if packed { 1 } else { natural_align };
        if let Some(explicit) = field.align {
            field_align = field_align.max(explicit);
        }
        if field.bit_width != Some(0) {
            align = align.max(field_align);
            size = size.max(field_size);
        } else if model.aapcs64 {
            // Clang RecordLayoutBuilder.cpp LayoutBitField: zero-width union fields contribute alignment but no storage.
            align = align.max(natural_align.max(field_align));
        }
        out.push(FieldLayout {
            offset: 0,
            bit_offset: 0,
            bit_width: field.bit_width.map(|width| width as u32),
        });
    }

    let final_align = align.max(struct_align.unwrap_or(1));
    Some(Layout {
        size: round_up(size, final_align),
        align: final_align,
        fields: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{StructField, Type};

    fn model() -> DataModel {
        DataModel::AARCH64
    }

    fn int(module: &mut Module) -> TypeId {
        module.add_type(Type::CInt)
    }

    fn build(fields: Vec<StructField>) -> (Module, TypeId) {
        let mut module = Module::new("layout");
        // Fields must reference earlier types, so the test helpers add them by
        // hand before calling in.
        let ty = module.add_type(Type::Struct {
            name: "S".into(),
            is_union: false,
            packed: false,
            align: None,
            fields,
        });
        (module, ty)
    }

    #[test]
    fn scalar_struct_layout_matches_lp64() {
        let (mut module, ty) = build(Vec::new());
        let int = int(&mut module);
        let char_ty = module.add_type(Type::CChar);
        module.types[ty] = Type::Struct {
            name: "S".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("a", char_ty), StructField::new("b", int)],
        };
        let layout = aggregate_layout(&module, ty, model()).unwrap();
        assert_eq!((layout.size, layout.align), (8, 4));
        assert_eq!(layout.fields[0].offset, 0);
        assert_eq!(layout.fields[1].offset, 4);
    }

    fn zero_width(ty: TypeId) -> StructField {
        StructField {
            name: String::new(),
            ty,
            bit_width: Some(0),
            align: None,
        }
    }

    fn bits(name: &str, ty: TypeId, width: u64) -> StructField {
        StructField {
            name: name.into(),
            ty,
            bit_width: Some(width),
            align: None,
        }
    }

    fn struct_type(
        name: &str,
        is_union: bool,
        packed: bool,
        align: Option<u64>,
        fields: Vec<StructField>,
    ) -> Type {
        Type::Struct {
            name: name.into(),
            is_union,
            packed,
            align,
            fields,
        }
    }

    // Fixed measurement table from `clang -std=c23` on LP64 arm64.
    #[test]
    fn bitfield_packed_and_aligned_layouts_match_clang() {
        let mut module = Module::new("layout");
        let uint = module.add_type(Type::CUInt);
        let int = module.add_type(Type::CInt);
        let byte = module.add_type(Type::CChar);

        let cross = module.add_type(struct_type(
            "Cross",
            false,
            false,
            None,
            vec![bits("a", uint, 4), bits("b", uint, 8), bits("c", uint, 4)],
        ));
        let layout = aggregate_layout(&module, cross, model()).unwrap();
        assert_eq!((layout.size, layout.align), (4, 4));
        assert_eq!(
            (layout.fields[0].offset, layout.fields[0].bit_offset),
            (0, 0)
        );
        assert_eq!(
            (layout.fields[1].offset, layout.fields[1].bit_offset),
            (0, 4)
        );
        assert_eq!(
            (layout.fields[2].offset, layout.fields[2].bit_offset),
            (1, 4)
        );

        let packed = module.add_type(struct_type(
            "PackedBits",
            false,
            true,
            None,
            vec![bits("a", uint, 4), bits("b", uint, 12)],
        ));
        let layout = aggregate_layout(&module, packed, model()).unwrap();
        assert_eq!((layout.size, layout.align), (2, 1));
        assert_eq!(
            (layout.fields[1].offset, layout.fields[1].bit_offset),
            (0, 4)
        );

        let zero = module.add_type(struct_type(
            "ZeroWidth",
            false,
            false,
            None,
            vec![
                bits("a", uint, 5),
                zero_width(uint),
                StructField::new("plain", int),
            ],
        ));
        let layout = aggregate_layout(&module, zero, model()).unwrap();
        assert_eq!((layout.size, layout.align), (8, 4));
        assert_eq!(
            (layout.fields[1].offset, layout.fields[1].bit_offset),
            (4, 0)
        );
        assert_eq!(layout.fields[2].offset, 4);

        let zero_char_tail = module.add_type(struct_type(
            "ZeroCharTail",
            false,
            false,
            None,
            vec![
                StructField::new("c", byte),
                zero_width(uint),
                StructField::new("d", byte),
            ],
        ));
        let layout = aggregate_layout(&module, zero_char_tail, model()).unwrap();
        assert_eq!((layout.size, layout.align), (5, 1));
        assert_eq!(layout.fields[2].offset, 4);
        let linux_layout = aggregate_layout(&module, zero_char_tail, DataModel::AARCH64_LINUX).unwrap();
        assert_eq!((linux_layout.size, linux_layout.align), (8, 4));
        assert_eq!(linux_layout.fields[2].offset, 4);

        let packed_zero = module.add_type(struct_type(
            "PackedZero",
            false,
            true,
            None,
            vec![
                StructField::new("c", byte),
                zero_width(uint),
                StructField::new("d", byte),
            ],
        ));
        let packed_linux = aggregate_layout(&module, packed_zero, DataModel::AARCH64_LINUX).unwrap();
        assert_eq!((packed_linux.size, packed_linux.align), (8, 4));
        assert_eq!(packed_linux.fields[2].offset, 4);
        let packed_darwin = aggregate_layout(&module, packed_zero, model()).unwrap();
        assert_eq!((packed_darwin.size, packed_darwin.align), (5, 1));

        let field_aligned = module.add_type(struct_type(
            "FieldAligned",
            false,
            false,
            None,
            vec![
                StructField::new("c", byte),
                StructField {
                    name: "x".into(),
                    ty: int,
                    bit_width: None,
                    align: Some(16),
                },
            ],
        ));
        let layout = aggregate_layout(&module, field_aligned, model()).unwrap();
        assert_eq!((layout.size, layout.align), (32, 16));
        assert_eq!(layout.fields[1].offset, 16);

        let struct_aligned = module.add_type(struct_type(
            "Aligned",
            false,
            false,
            Some(16),
            vec![StructField::new("c", byte)],
        ));
        let layout = aggregate_layout(&module, struct_aligned, model()).unwrap();
        assert_eq!((layout.size, layout.align), (16, 16));
    }

    #[test]
    fn union_and_flexible_array_layouts_match_clang() {
        let mut module = Module::new("layout");
        let int = module.add_type(Type::CInt);
        let double = module.add_type(Type::CDouble);
        let byte = module.add_type(Type::CChar);
        let bytes = module.add_type(Type::Array {
            element: byte,
            length: 8,
        });
        let mix = module.add_type(struct_type(
            "Mix",
            true,
            false,
            None,
            vec![
                StructField::new("i", int),
                StructField::new("d", double),
                StructField::new("bytes", bytes),
            ],
        ));
        let layout = aggregate_layout(&module, mix, model()).unwrap();
        assert_eq!((layout.size, layout.align), (8, 8));
        assert!(layout.fields.iter().all(|field| field.offset == 0));

        let zero_union = module.add_type(struct_type(
            "ZeroUnion",
            true,
            false,
            None,
            vec![zero_width(int), StructField::new("c", byte)],
        ));
        let layout = aggregate_layout(&module, zero_union, model()).unwrap();
        assert_eq!((layout.size, layout.align), (1, 1));
        let linux_layout = aggregate_layout(&module, zero_union, DataModel::AARCH64_LINUX).unwrap();
        assert_eq!((linux_layout.size, linux_layout.align), (4, 4));

        let flex_array = module.add_type(Type::Array {
            element: byte,
            length: 0,
        });
        let flex = module.add_type(struct_type(
            "Flex",
            false,
            false,
            None,
            vec![
                StructField::new("count", int),
                StructField::new("data", flex_array),
            ],
        ));
        let layout = aggregate_layout(&module, flex, model()).unwrap();
        assert_eq!((layout.size, layout.align), (4, 4));
        assert_eq!(layout.fields[1].offset, 4);
    }

    // Apple Clang 21 on Darwin arm64: `_Atomic(_Bool)` is 1/1, `_Atomic(int)`
    // 4/4 and `_Atomic(void *)` 8/8.
    #[test]
    fn atomic_layout_equals_the_contained_type() {
        let mut module = Module::new("layout");
        let byte = module.add_type(Type::CChar);
        let int = module.add_type(Type::CInt);
        let pointer = module.add_type(Type::Pointer(int));
        let atomic_byte = module.add_type(Type::Atomic(byte));
        let atomic_int = module.add_type(Type::Atomic(int));
        let atomic_pointer = module.add_type(Type::Atomic(pointer));
        assert_eq!(type_size_align(&module, atomic_byte, model()), Some((1, 1)));
        assert_eq!(type_size_align(&module, atomic_int, model()), Some((4, 4)));
        assert_eq!(
            type_size_align(&module, atomic_pointer, model()),
            Some((8, 8))
        );
    }
}

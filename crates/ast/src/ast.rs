use cst::{CstAttributeGroup, CstParam, CstType, Nullability, TagKind, TypePrim};

// ─── Type node ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct AstType {
    pub prim: TypePrim,
    pub is_pointer: bool,
    pub is_const: bool,
    pub is_volatile: bool,
    /// C99 `restrict` qualifier (`int *restrict p`). Valid only on pointers.
    pub is_restrict: bool,
    pub is_block: bool,
    pub is_fn_ptr: bool,
    pub is_function_type: bool,
    pub is_array: bool,
    pub is_struct: bool,
    /// Which C keyword introduced this tag (`struct` / `union` / `enum`).
    /// Codegen must echo it verbatim — `enum Mode` rendered as `struct Mode`
    /// is an incompatible-type error in C.
    pub tag: TagKind,
    pub is_unsigned: bool,
    /// Explicit `signed char`; plain `char` remains target-dependent.
    pub is_signed_char: bool,
    /// C99 `_Complex` (§6.2.5p13) — codegen echoes the keyword after the base
    /// type (`float _Complex`).
    pub is_complex: bool,
    pub is_long_double: bool,
    pub is_tuzo_bool: bool,
    /// C11 `_Atomic` applied as a type qualifier (`int _Atomic`).
    pub is_atomic: bool,
    /// C11 `_Atomic(type)` type specifier, equivalent to Clang's AtomicType.
    pub is_atomic_type: bool,
    pub array_size: i32,
    /// Symbolic array size identifier when the source used a macro/enum
    /// constant (e.g. `FSNode *_children[MAX_CHILDREN];`). When Some, codegen
    /// emits `T[MAX_CHILDREN]` rather than `T[]` (flexible array member),
    /// which C forbids outside the trailing field.
    pub array_size_name: Option<String>,
    pub array_bound: Option<Box<AstExpr>>,
    pub subtype: Option<Box<AstType>>,
    pub block_params: Option<Box<AstType>>,
    pub block_name: Option<String>,
    pub attributes: Vec<String>,
    pub next: Option<Box<AstType>>,
    pub type_args: Vec<AstType>,
    pub name: Option<String>,
    pub class_ref: Option<String>,
    pub protocol_ref: Option<String>,
    pub protocol_refs: Vec<String>,
    /// Nullability annotation, carried through from `CstType` for the checker.
    /// Codegen never reads it (zero runtime cost, same contract as ObjC).
    pub nulls: Nullability,
    /// Anonymous inline struct/union body, as raw source text (`{ … }`), for a
    /// type spelled `struct { … }` directly in a declaration. Codegen re-emits
    /// it verbatim; without it the type collapsed to `int` and every field
    /// access on it was rejected by the C compiler.
    pub anon_struct_body: Option<String>,
    /// Members of that inline body, elaborated. Layout consumers (TUIR) need
    /// the declarations themselves, not just the raw text.
    pub anon_struct_fields: Vec<AstDecl>,
    /// GNU attributes at the tag position of the inline body.
    pub anon_struct_attributes: Vec<String>,
    /// C23 attribute groups at the same position.
    pub anon_struct_std_attributes: Vec<CstAttributeGroup>,
    pub function_type_attributes: Vec<CstAttributeGroup>,
    /// Function-pointer type whose parameter list ends in `...` — see
    /// [`cst::CstType::is_variadic`]. Codegen must emit the ellipsis.
    pub is_variadic: bool,
    /// C23 bit-precise integer type `_BitInt(N)` (ISO/IEC 9899:2024 6.7.3.1).
    /// `prim` stays `Int`; signedness is `is_unsigned`, width is part of the
    /// type identity. See `docs/plans/c23_bitint_evidence.md`.
    pub is_bitint: bool,
    /// Constant-folded width; `None` when the width needs type layout.
    pub bitint_width: Option<u32>,
    /// Original width spelling for lossless re-emission.
    pub bitint_width_text: Option<String>,
    pub bitint_width_expr: Option<Box<AstExpr>>,
    pub typeof_type: Option<Box<AstType>>,
    pub typeof_expr: Option<Box<AstExpr>>,
    pub typeof_unqual: bool,
    /// C23 `nullptr_t` (ISO/IEC 9899:2024 6.4.4.6): pointer-sized and
    /// distinct from `void *`. Conversion rules (pointers and `_Bool` only)
    /// are applied by the checker; codegen lowers `nullptr` to a C17 null
    /// pointer constant.
    pub is_nullptr_t: bool,
}

/// Typed named tail of a Tuzo callable (`int values...`).
#[derive(Debug, Clone)]
pub struct AstTypedVariadicParam {
    pub par_type: Box<AstType>,
    pub name: String,
    pub span: Option<cst::SourceSpan>,
}

/// Conversion selected for a `%?` placeholder. There is no runtime type
/// query — the static type must name exactly one C conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoConv {
    /// `_Bool`: printed as `true`/`false`; not scannable.
    Bool,
    /// A scalar conversion character plus its printf/scanf length modifier.
    Scalar { len: &'static str, conv: char },
    /// `char *` / `char []` — `%s`.
    Str,
    /// An object pointer — lowered to its `description` before printing.
    Object,
    /// A named pointer whose class/struct nature the caller resolves.
    NamedPtr,
    /// An untyped/block/function pointer — `%p`.
    Ptr,
    /// A C enum — `%d`, with an `int *` cast on the scanf path.
    Enum,
}

/// A source value after evaluation in its own type, before initialization.
#[derive(Clone, Copy)]
pub enum ConstexprNumber {
    Signed(i128),
    Unsigned(u128),
    Float(f64),
}

#[derive(Clone, Copy)]
pub enum ConstexprNumericType {
    Integer { bits: u32, unsigned: bool },
    Float32,
    Float64,
}

impl ConstexprNumber {
    // Clang SemaInit.cpp (CheckC23ConstexprInitConversion) checks the implicit
    // conversion; SemaOverload.cpp (getNarrowingKind) distinguishes value loss
    // from float-to-integer conversions, which are disallowed even for 1.0.
    pub fn exactly_representable_in(self, target: ConstexprNumericType) -> bool {
        use ConstexprNumericType::*;
        if let Integer { bits, .. } = target {
            if !(1..=128).contains(&bits) {
                return false;
            }
        }
        let magnitude = match self {
            Self::Signed(n) => n.unsigned_abs(),
            Self::Unsigned(n) => n,
            Self::Float(n) => {
                return n.is_finite()
                    && match target {
                        Integer { .. } => false,
                        Float32 => f64::from(n as f32) == n,
                        Float64 => true,
                    };
            }
        };
        match target {
            Integer { bits, unsigned } => {
                if matches!(self, Self::Signed(n) if n < 0) {
                    !unsigned && magnitude <= 1u128 << (bits - 1)
                } else {
                    let value_bits = if unsigned { bits } else { bits - 1 };
                    bits == 128 && unsigned || u128::BITS - magnitude.leading_zeros() <= value_bits
                }
            }
            Float32 | Float64 => {
                let precision = if matches!(target, Float32) {
                    f32::MANTISSA_DIGITS
                } else {
                    f64::MANTISSA_DIGITS
                };
                // Count significant integer bits without a lossy float round trip;
                // also ensure the highest set bit fits the destination exponent.
                let significant = if magnitude == 0 {
                    0
                } else {
                    u128::BITS - magnitude.leading_zeros() - magnitude.trailing_zeros()
                };
                let highest_bit = u128::BITS - magnitude.leading_zeros();
                let max_exponent = if matches!(target, Float32) { 128 } else { 1024 };
                magnitude == 0 || significant <= precision && highest_bit <= max_exponent
            }
        }
    }
}

impl AstType {
    pub fn new(prim: TypePrim) -> Self {
        AstType {
            prim,
            is_pointer: false,
            is_const: false,
            is_volatile: false,
            is_restrict: false,
            is_block: false,
            is_fn_ptr: false,
            is_function_type: false,
            is_array: false,
            is_struct: false,
            tag: TagKind::None,
            is_unsigned: false,
            is_signed_char: false,
            is_complex: false,
            is_long_double: false,
            is_tuzo_bool: false,
            is_atomic: false,
            is_atomic_type: false,
            array_size: 0,
            subtype: None,
            block_params: None,
            block_name: None,
            attributes: Vec::new(),
            next: None,
            type_args: Vec::new(),
            name: None,
            class_ref: None,
            protocol_ref: None,
            protocol_refs: Vec::new(),
            array_size_name: None,
            array_bound: None,
            nulls: Nullability::Unspecified,
            anon_struct_body: None,
            anon_struct_fields: Vec::new(),
            anon_struct_attributes: Vec::new(),
            anon_struct_std_attributes: Vec::new(),
            function_type_attributes: Vec::new(),
            is_variadic: false,
            is_bitint: false,
            bitint_width: None,
            bitint_width_text: None,
            bitint_width_expr: None,
            typeof_type: None,
            typeof_expr: None,
            typeof_unqual: false,
            is_nullptr_t: false,
        }
    }

    /// The type of the C23 `nullptr` constant: pointer-sized, pointer-like
    /// for conversions, but a distinct type (not `void *`).
    pub fn nullptr_t() -> Self {
        let mut t = AstType::new(TypePrim::Void);
        t.is_pointer = true;
        t.is_nullptr_t = true;
        t
    }

    /// Underlying conversion of the C scalar typedefs the front end leaves
    /// unexpanded. `%?` resolves its conversion from the static type, so a
    /// `size_t` argument needs `z`/`u` even though `prim` is only `Named`.
    /// Unknown typedefs return `None` — guessing their arity would misprint.
    fn scalar_alias_conv(&self) -> Option<(&'static str, char)> {
        if self.is_pointer || self.is_array || self.prim != TypePrim::Named {
            return None;
        }
        Some(match self.name.as_deref()? {
            "size_t" => ("z", 'u'),
            "ssize_t" | "ptrdiff_t" | "intptr_t" => ("t", 'd'),
            "uintptr_t" => ("t", 'u'),
            "intmax_t" => ("j", 'd'),
            "uintmax_t" => ("j", 'u'),
            "int8_t" => ("hh", 'd'),
            "uint8_t" => ("hh", 'u'),
            "int16_t" => ("h", 'd'),
            "uint16_t" => ("h", 'u'),
            "int32_t" => ("", 'd'),
            "uint32_t" => ("", 'u'),
            "int64_t" => ("ll", 'd'),
            "uint64_t" => ("ll", 'u'),
            _ => return None,
        })
    }

    /// Compile-time conversion for an *output* `%?` placeholder
    /// (`NPPrintf`/`NPPrintln`). `None` means the static type has no
    /// unambiguous C conversion; the checker rejects it rather than guessing
    /// at runtime.
    pub fn auto_output_conv(&self) -> Option<AutoConv> {
        if self.is_atomic_type {
            return self.subtype.as_deref().and_then(|t| t.auto_output_conv());
        }
        if self.tag == TagKind::Enum && !self.is_pointer {
            return Some(AutoConv::Enum);
        }
        if self.is_complex || self.is_bitint || (self.is_struct && !self.is_pointer) {
            return None;
        }
        if self.is_array {
            let elem = self.subtype.as_deref().unwrap_or(self);
            return Some(if elem.prim == TypePrim::Char {
                AutoConv::Str
            } else {
                AutoConv::Ptr
            });
        }
        if self.is_block || self.is_fn_ptr || self.is_function_type || self.is_nullptr_t {
            return Some(AutoConv::Ptr);
        }
        // Objects spell `id`/`Class` without a `*` in the source; codegen
        // renders all of them as pointers.
        if matches!(
            self.prim,
            TypePrim::Id | TypePrim::Instancetype | TypePrim::Class
        ) {
            return Some(AutoConv::Object);
        }
        if self.is_pointer {
            return Some(match self.prim {
                TypePrim::Char => AutoConv::Str,
                TypePrim::Named => AutoConv::NamedPtr,
                _ => AutoConv::Ptr,
            });
        }
        if let Some((len, conv)) = self.scalar_alias_conv() {
            return Some(AutoConv::Scalar { len, conv });
        }
        // `<stdbool.h>`'s `bool` and runtime.h's `Bool` arrive as unexpanded
        // typedef spellings; they are still the boolean type.
        if self.prim == TypePrim::Named && matches!(self.name.as_deref(), Some("bool" | "Bool")) {
            return Some(AutoConv::Bool);
        }
        Some(match self.prim {
            TypePrim::Bool => AutoConv::Bool,
            TypePrim::Char => AutoConv::Scalar { len: "", conv: 'c' },
            TypePrim::Short => AutoConv::Scalar {
                len: "h",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned => AutoConv::Scalar {
                len: "",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Long => AutoConv::Scalar {
                len: "l",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::LongLong => AutoConv::Scalar {
                len: "ll",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Float | TypePrim::Double => AutoConv::Scalar { len: "", conv: 'g' },
            _ => return None,
        })
    }

    /// Compile-time conversion for an *input* `%?` placeholder (`NPScanf`),
    /// applied to the pointee of the `&target` argument. `None` = not
    /// scannable without an explicit specifier (buffers need a width,
    /// `_Bool` has no legal `int *` alias, aggregates are not scalar).
    pub fn auto_input_conv(&self) -> Option<AutoConv> {
        if self.is_atomic_type {
            return self.subtype.as_deref().and_then(|t| t.auto_input_conv());
        }
        if self.tag == TagKind::Enum && !self.is_pointer {
            return Some(AutoConv::Enum);
        }
        if self.is_complex || self.is_bitint || self.is_const {
            return None;
        }
        if self.is_pointer
            || self.is_array
            || self.is_struct
            || self.is_block
            || self.is_fn_ptr
            || self.is_function_type
            || self.is_nullptr_t
        {
            return None;
        }
        if let Some((len, conv)) = self.scalar_alias_conv() {
            return Some(AutoConv::Scalar { len, conv });
        }
        Some(match self.prim {
            TypePrim::Char => AutoConv::Scalar { len: "", conv: 'c' },
            TypePrim::Short => AutoConv::Scalar {
                len: "h",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Int | TypePrim::Signed | TypePrim::Unsigned => AutoConv::Scalar {
                len: "",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Long => AutoConv::Scalar {
                len: "l",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::LongLong => AutoConv::Scalar {
                len: "ll",
                conv: if self.is_unsigned { 'u' } else { 'd' },
            },
            TypePrim::Float => AutoConv::Scalar { len: "", conv: 'f' },
            TypePrim::Double => AutoConv::Scalar {
                len: "l",
                conv: 'f',
            },
            _ => return None,
        })
    }

    /// Convert a CST type into an AST type, resolving the class reference for
    /// pointer-to-named-class types (`Foo *`).
    pub fn from_cst_type(ct: &CstType) -> AstType {
        let mut t = AstType::new(ct.prim);
        t.is_pointer = ct.is_pointer;
        t.is_const = ct.is_const;
        t.is_volatile = ct.is_volatile;
        t.is_restrict = ct.is_restrict;
        t.is_unsigned = ct.is_unsigned;
        t.is_signed_char = ct.is_signed_char;
        t.is_complex = ct.is_complex;
        t.is_long_double = ct.is_long_double;
        t.is_tuzo_bool = ct.is_tuzo_bool;
        t.is_atomic = ct.is_atomic;
        t.is_atomic_type = ct.is_atomic_type;
        t.is_struct = ct.is_struct;
        t.tag = ct.tag;
        t.is_block = ct.is_block;
        t.is_fn_ptr = ct.is_fn_ptr;
        t.is_function_type = ct.is_function_type;
        t.is_variadic = ct.is_variadic;
        t.is_bitint = ct.is_bitint;
        t.bitint_width = ct.bitint_width;
        t.bitint_width_text = ct.bitint_width_text.clone();
        t.typeof_type = ct
            .typeof_type
            .as_deref()
            .map(Self::from_cst_type)
            .map(Box::new);
        t.typeof_unqual = ct.typeof_unqual;
        t.next = ct
            .next
            .as_ref()
            .map(|next| Box::new(Self::from_cst_type(next)));
        t.nulls = ct.nulls;
        t.block_name = ct.block_name.clone();
        t.attributes = ct.attributes.clone();
        t.block_params = ct
            .block_params
            .as_ref()
            .map(|bp| Box::new(AstType::from_cst_type(bp)));
        // Carry the angle surface across: generic arguments AND protocol
        // qualifications. Dropping them here made `NPObject<FSNodeProtocol> *`
        // parameters arrive at the checker as bare `NPObject *`, so the
        // receiver-visibility check could not see the conformance bound and
        // rejected legal sends (vfs_event_bus_test `[node nodeName]`). The
        // inverse `to_cst_type` already round-trips both.
        t.protocol_refs = ct.protocols.clone();
        t.type_args = ct
            .type_args
            .iter()
            .map(|a| AstType::from_cst_type(a))
            .collect();
        t.anon_struct_body = ct.anon_struct_body.clone();
        t.anon_struct_attributes = ct.anon_struct_attributes.clone();
        t.anon_struct_std_attributes = ct.anon_struct_std_attributes.clone();
        t.function_type_attributes = ct.function_type_attributes.clone();
        if let Some(ref name) = ct.name {
            t.name = Some(name.clone());
            t.class_ref = Some(name.clone());
        }
        if let Some(ref sub) = ct.subtype {
            if ct.is_pointer {
                if let Some(ref sname) = sub.name {
                    t.name = Some(sname.clone());
                    t.class_ref = Some(sname.clone());
                }
                t.prim = sub.prim;
            }
            t.subtype = Some(Box::new(AstType::from_cst_type(sub)));
        }
        t
    }

    /// Rebuild a CST type from an AST type — the inverse of `from_cst_type`
    /// on the surface that round-trips through it (primitives, pointers,
    /// named/struct types, generics, arrays). Used by lowering passes that
    /// must hand AST-typed parameters back to CST-shaped consumers (e.g. the
    /// async block-literal thunk builder re-creates a `CstParam` chain from
    /// the elaborator-normalized `Vec<(AstType, String)>`).
    pub fn to_cst_type(&self) -> CstType {
        let mut ct = CstType::new(self.prim);
        ct.is_pointer = self.is_pointer;
        ct.is_const = self.is_const;
        ct.is_volatile = self.is_volatile;
        ct.is_restrict = self.is_restrict;
        ct.is_block = self.is_block;
        ct.is_array = self.is_array;
        ct.is_struct = self.is_struct;
        ct.is_fn_ptr = self.is_fn_ptr;
        ct.is_function_type = self.is_function_type;
        ct.is_variadic = self.is_variadic;
        ct.is_bitint = self.is_bitint;
        ct.attributes = self.attributes.clone();
        ct.function_type_attributes = self.function_type_attributes.clone();
        ct.bitint_width = self.bitint_width;
        ct.bitint_width_text = self.bitint_width_text.clone();
        ct.next = self.next.as_ref().map(|next| Box::new(next.to_cst_type()));
        ct.is_complex = self.is_complex;
        ct.is_long_double = self.is_long_double;
        ct.is_tuzo_bool = self.is_tuzo_bool;
        ct.is_atomic = self.is_atomic;
        ct.is_atomic_type = self.is_atomic_type;
        ct.is_unsigned = self.is_unsigned;
        ct.is_signed_char = self.is_signed_char;
        ct.tag = self.tag;
        ct.array_size = self.array_size;
        ct.array_size_name = self.array_size_name.clone();
        ct.block_name = self.block_name.clone();
        ct.block_params = self
            .block_params
            .as_ref()
            .map(|bp| Box::new(bp.to_cst_type()));
        ct.protocols = self.protocol_refs.clone();
        ct.type_args = self.type_args.iter().map(|t| t.to_cst_type()).collect();
        ct.nulls = self.nulls;
        // from_cst_type pulls a pointer's target name up into the outer type;
        // mirror that by pushing the name back down into the subtype so the
        // round-trip is stable.
        if self.is_pointer
            || self.is_atomic_type
            || self.is_block
            || self.is_fn_ptr
            || self.is_function_type
        {
            if let Some(ref sub) = self.subtype {
                ct.subtype = Some(Box::new(sub.to_cst_type()));
            } else if self.is_pointer {
                if let Some(ref name) = self.name {
                    let mut sub = CstType::new(self.prim);
                    sub.name = Some(name.clone());
                    sub.is_struct = self.is_struct;
                    sub.type_args = ct.type_args.clone();
                    ct.subtype = Some(Box::new(sub));
                }
            }
        }
        ct.name = self.name.clone();
        ct
    }

    /// True if this type is a pointer-to-object, `id`, `instancetype`, or `Class`.
    pub fn is_object(&self) -> bool {
        self.is_pointer
            || self.prim == TypePrim::Id
            || self.prim == TypePrim::Instancetype
            || self.prim == TypePrim::Class
    }
}

#[cfg(test)]
mod type_qualifier_tests {
    use super::*;

    #[test]
    fn block_parameter_chain_round_trips() {
        let mut cst = CstType::new(TypePrim::Int);
        cst.is_block = true;
        let mut first = CstType::new(TypePrim::Int);
        let mut second = CstType::new(TypePrim::Float);
        second.next = Some(Box::new(CstType::new(TypePrim::Bool)));
        first.next = Some(Box::new(second));
        cst.block_params = Some(Box::new(first));

        let ast = AstType::from_cst_type(&cst);
        let first = ast.block_params.as_ref().unwrap();
        assert_eq!(first.prim, TypePrim::Int);
        let second = first.next.as_ref().unwrap();
        assert_eq!(second.prim, TypePrim::Float);
        assert_eq!(second.next.as_ref().unwrap().prim, TypePrim::Bool);

        let round_trip = ast.to_cst_type();
        let first = round_trip.block_params.as_ref().unwrap();
        assert_eq!(first.prim, TypePrim::Int);
        let second = first.next.as_ref().unwrap();
        assert_eq!(second.prim, TypePrim::Float);
        let third = second.next.as_ref().unwrap();
        assert_eq!(third.prim, TypePrim::Bool);
        assert!(third.next.is_none());
    }

    #[test]
    fn callable_variadic_marker_round_trips() {
        for kind in 0..3 {
            let mut cst = CstType::new(TypePrim::Int);
            cst.is_block = kind == 0;
            cst.is_fn_ptr = kind == 1;
            cst.is_function_type = kind == 2;
            cst.is_variadic = true;

            let ast = AstType::from_cst_type(&cst);
            assert!(ast.is_variadic);
            assert!(ast.to_cst_type().is_variadic);
        }
    }

    #[test]
    fn callable_pointer_return_type_round_trips() {
        for kind in 0..3 {
            let mut cst = CstType::new(TypePrim::Int);
            cst.is_block = kind == 0;
            cst.is_fn_ptr = kind == 1;
            cst.is_function_type = kind == 2;
            let mut result = CstType::new(TypePrim::Int);
            result.is_pointer = true;
            let mut pointee = CstType::new(TypePrim::Int);
            pointee.is_const = true;
            result.subtype = Some(Box::new(pointee));
            cst.subtype = Some(Box::new(result));

            let ast = AstType::from_cst_type(&cst);
            let round_trip = ast.to_cst_type();
            let result = round_trip.subtype.as_ref().unwrap();
            assert!(result.is_pointer);
            let pointee = result.subtype.as_ref().unwrap();
            assert_eq!(pointee.prim, TypePrim::Int);
            assert!(pointee.is_const);
        }
    }

    #[test]
    fn volatile_round_trips_through_ast_types() {
        let mut cst = CstType::new(TypePrim::Int);
        cst.is_pointer = true;
        cst.is_volatile = true;
        let mut base = CstType::new(TypePrim::Int);
        base.is_volatile = true;
        cst.subtype = Some(Box::new(base));

        let ast = AstType::from_cst_type(&cst);
        assert!(ast.is_volatile);
        assert!(ast.subtype.as_ref().unwrap().is_volatile);

        let round_trip = ast.to_cst_type();
        assert!(round_trip.is_volatile);
        assert!(round_trip.subtype.as_ref().unwrap().is_volatile);
    }
}

pub enum ArrayInitEvent<'a, 'p> {
    Element {
        expr: &'a AstExpr,
        indices: &'p [usize],
    },
    MissingBraces {
        first: &'a AstExpr,
        last: &'a AstExpr,
    },
}

pub fn walk_array_initializer<'a>(
    ty: &AstType,
    init: &'a AstExpr,
    mut visit: impl FnMut(ArrayInitEvent<'a, '_>),
) {
    fn walk<'a>(
        bounds: &[Option<usize>],
        items: &mut &'a [AstExpr],
        path: &mut Vec<usize>,
        explicit: bool,
        string_rows: bool,
        visit: &mut impl FnMut(ArrayInitEvent<'a, '_>),
    ) {
        let mut index = 0;
        while let Some(item) = items.first() {
            if let AstExprData::DesignatedInit { designators, expr } = &item.data {
                if !explicit {
                    break;
                }
                let [AstDesignator::Index(key)] = designators.as_slice() else {
                    break;
                };
                let AstExprData::Int(key) = key.data else {
                    break;
                };
                let Ok(key) = usize::try_from(key) else {
                    break;
                };
                if bounds[0].is_some_and(|n| key >= n)
                    || (bounds.len() > 1
                        && !matches!(expr.data, AstExprData::InitList(_))
                        && !(string_rows
                            && bounds.len() == 2
                            && matches!(expr.data, AstExprData::String(_))))
                {
                    break;
                }
                *items = &items[1..];
                index = key + 1;
                continue;
            }
            if bounds[0].is_some_and(|n| index >= n) {
                break;
            }
            path.push(index);
            if bounds.len() == 1
                || (string_rows && bounds.len() == 2 && matches!(item.data, AstExprData::String(_)))
            {
                visit(ArrayInitEvent::Element {
                    expr: item,
                    indices: path,
                });
                *items = &items[1..];
            } else if let AstExprData::InitList(nested) = &item.data {
                walk(
                    &bounds[1..],
                    &mut nested.as_slice(),
                    path,
                    true,
                    string_rows,
                    visit,
                );
                *items = &items[1..];
            } else {
                let before = *items;
                walk(&bounds[1..], items, path, false, string_rows, visit);
                if before.len() == items.len() {
                    path.pop();
                    break;
                }
                visit(ArrayInitEvent::MissingBraces {
                    first: item,
                    last: &before[before.len() - items.len() - 1],
                });
            }
            path.pop();
            index += 1;
        }
    }

    let AstExprData::InitList(items) = &init.data else {
        return;
    };
    let mut current = ty;
    let mut bounds = Vec::new();
    while current.is_array {
        bounds.push((current.array_size > 0).then_some(current.array_size as usize));
        let Some(element) = current.subtype.as_deref() else {
            return;
        };
        current = element;
    }
    bounds.reverse();
    if bounds.is_empty() || bounds[1..].contains(&None) {
        return;
    }
    if bounds.len() > 1
        && !current.is_pointer
        && (current.is_struct || current.prim == TypePrim::Named)
    {
        return;
    }
    walk(
        &bounds,
        &mut items.as_slice(),
        &mut Vec::new(),
        true,
        current.prim == TypePrim::Char && !current.is_pointer,
        &mut visit,
    );
}

// ─── Expression kinds ────────────────────────────────────────────────────────

/// One link of a C99 designated-initializer designator chain:
/// `.field` or `[index]`. A full designator is a chain, e.g. `[2].y`.
#[derive(Debug, Clone)]
pub enum AstDesignator {
    Member(String),
    Index(Box<AstExpr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstExprKind {
    Int,
    Float,
    Char,
    String,
    AtString,
    Bool,
    Nil,
    Null,
    /// C23 `nullptr` (ISO/IEC 9899:2024 6.4.4.6): a predefined null pointer
    /// constant of type `nullptr_t`, distinct from the integer `0`. The payload
    /// is `AstExprData::Int(0)` so null-pointer-constant tests keep working;
    /// `expr_type` carries the `nullptr_t` marker.
    Nullptr,
    Self_,
    Super,
    Selector,
    VarRef,
    IvarRef,
    PropRef,
    MsgSend,
    FuncCall,
    StructEquality,
    Unary,
    Binary,
    Assign,
    Cast,
    BlockLit,
    ArrayLit,
    InitList,
    DictLit,
    DesignatedInit,
    Subscript,
    Comma,
    Paren,
    Sizeof,
    Alignof,
    Ternary,
    TypeLiteral,
    /// `await <expr>` — suspension point (async methods only). The async
    /// desugar pass splits the enclosing body at these nodes.
    Await,
    /// `@(expr)` — boxed-expression literal. The checker rewrites it into the
    /// `NPNumber` factory matching the expression's static type; a codegen
    /// fallback arm keeps `-fno-checker` from emitting bad C.
    Boxed,
    /// GNU C statement expression `({ stmts...; value; })` — the EH backend
    /// emits one per caught evaluation. The value is the last expression
    /// statement of the body.
    StmtExpr,
    CheckedSequence,
    WeakByrefRef,
    /// The enclosing call must check the flag before consuming this argument.
    CheckedCallArgument,
    BorrowedCallArgument,
    CheckedWeakByrefArgument,
    CheckedDiscard,
    /// C11 `_Generic` generic selection (§6.5.1) — passed through to the C
    /// compiler, which selects the association by the controlling type.
    Generic,
}

#[derive(Debug, Clone)]
pub struct AstExpr {
    pub kind: AstExprKind,
    pub expr_type: Option<Box<AstType>>,
    pub line: usize,
    pub col: usize,
    /// Exclusive end of the node's extent, same convention as `line` / `col`
    /// (flattened-buffer line, source column). `0` = no source origin — a node
    /// the compiler synthesized. Resolve the pair with
    /// `SourceMap::span_from_node`; this is the shared position model, not a
    /// second one (`docs/plans/source_locations_debug_lsp_plan.md`).
    pub end_line: usize,
    pub end_col: usize,
    pub data: AstExprData,
}

#[derive(Debug, Clone)]
pub enum AstExprData {
    Int(i64),
    Float(f64),
    /// Imaginary-suffixed float literal (`2.0i`) preserved verbatim.
    FloatRaw(String),
    Char(i64),
    String(String),
    AtString(String),
    Bool(bool),
    VarRef {
        sym: Option<String>,
        name: String,
    },
    IvarRef {
        ivar: Option<String>,
        cls: Option<String>,
        obj: Box<AstExpr>,
    },
    PropRef {
        prop: Option<String>,
        cls: Option<String>,
        obj: Box<AstExpr>,
        name: String,
        is_arrow: bool,
    },
    MsgSend {
        receiver: Box<AstExpr>,
        method: Option<String>,
        vtable_index: i32,
        is_class_method: bool,
        is_super: bool,
        super_name: Option<String>,
        selector: String,
        args: Vec<AstExpr>,
    },
    FuncCall {
        value_type_receiver: Option<((usize, usize), (usize, usize))>,
        func: Option<String>,
        name: String,
        callee: Option<Box<AstExpr>>,
        args: Vec<AstExpr>,
    },
    Unary {
        op: i32,
        operand: Box<AstExpr>,
        is_postfix: bool,
    },
    Binary {
        op: i32,
        left: Box<AstExpr>,
        right: Box<AstExpr>,
    },
    Assign {
        target: Box<AstExpr>,
        value: Box<AstExpr>,
    },
    Cast {
        target_type: AstType,
        expr: Box<AstExpr>,
    },
    ArrayLit(Vec<AstExpr>),
    InitList(Vec<AstExpr>),
    /// A single C99 designated-initializer entry inside an `InitList`:
    /// `.field = expr` / `[index] = expr` / a chain like `[2].y = 6`.
    DesignatedInit {
        designators: Vec<AstDesignator>,
        expr: Box<AstExpr>,
    },
    DictLit {
        keys: Vec<AstExpr>,
        values: Vec<AstExpr>,
    },
    Comma(Vec<AstExpr>),
    /// `(expr)` — a grouping the user wrote explicitly. The elaborator used to
    /// unwrap these transparently, which dropped the grouping: `(a = b) != c`
    /// was emitted as `a = b != c` (assignment swallowed the comparison —
    /// `while ((v = va_arg(ap, int)) != 0)` miscompiled). Keeping the node lets
    /// codegen re-emit the parentheses.
    Paren(Box<AstExpr>),
    Subscript {
        object: Box<AstExpr>,
        key: Box<AstExpr>,
    },
    Sizeof {
        type_expr: AstType,
        expr: Option<Box<AstExpr>>,
    },
    Alignof(AstType),
    /// Async block literal `async T? ^…` (async_soft_keywords_plan §5):
    /// carries its own `is_async` so a plain block never inherits async
    /// context (§5.3-1: `await` inside a plain block is an error).
    Block {
        params: Vec<(AstType, String)>,
        return_type: Option<Box<AstType>>,
        body: Option<Box<AstStmt>>,
        is_async: bool,
    },
    Ternary {
        cond: Box<AstExpr>,
        then: Box<AstExpr>,
        else_: Box<AstExpr>,
    },
    Selector(String),
    TypeLiteral(AstType),
    /// `await <expr>` — the awaited expression (message send / call).
    Await {
        inner: Box<AstExpr>,
        cancel_exit: Option<Box<AstStmt>>,
    },
    TaskAwait {
        task: Box<AstExpr>,
        consume: bool,
        cancel_exit: Box<AstStmt>,
    },
    TaskObserve {
        task: Box<AstExpr>,
        consume: bool,
        cancel_exit: Option<Box<AstStmt>>,
    },
    /// `@(expr)` — the boxed expression, before the checker rewrites it into
    /// the `NPNumber` factory matching its static type.
    Boxed(Box<AstExpr>),
    /// `({ ... })` statement expression body: the statements exactly as
    /// written, last expression statement included (it carries the value).
    StmtExpr(Vec<AstStmt>),
    /// C11 `_Generic(control, assoc-list)` (§6.5.1). Tuzoc carries it through
    /// to the generated C; the selected association's type is the construct's
    /// static type, decided by the C compiler.
    Generic {
        control: Box<AstExpr>,
        assocs: Vec<AstGenericAssoc>,
    },
}

/// One association of a `_Generic` selection: `type-name : expr`, or
/// `default : expr` when `type_name` is `None`.
#[derive(Debug, Clone)]
pub struct AstGenericAssoc {
    pub type_name: Option<AstType>,
    pub expr: AstExpr,
}

// ─── Statement kinds ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstStmtKind {
    Expr,
    Compound,
    If,
    Switch,
    Case,
    Default,
    While,
    Do,
    For,
    ForIn,
    Break,
    Continue,
    Return,
    Goto,
    Label,
    Throw,
    Try,
    Catch,
    Finally,
    Synchronized,
    Autoreleasepool,
    NoArc,
    Decl,
    Asm,
    Defer,
    /// C23 attribute-declaration (`[[fallthrough]];`) or a statement carrying
    /// leading standard attributes (`[[likely]] if (...)`,
    /// `[[maybe_unused]] label:`).
    Attributed,
    /// `switch` containing at least one pattern arm — lowered to goto/if
    /// dispatch by the pattern crate (Step 3.95), before ARC sees it.
    SwitchPat,
}

#[derive(Debug, Clone)]
pub struct AstStmt {
    pub kind: AstStmtKind,
    pub line: usize,
    pub col: usize,
    /// Exclusive end of the node's extent (see [`AstExpr::end_line`]).
    pub end_line: usize,
    pub end_col: usize,
    pub data: AstStmtData,
}

/// One pattern arm of a `SwitchPat` (`case <pattern> when <guard>: body`).
#[derive(Debug, Clone)]
pub struct AstArm {
    pub pattern: AstPattern,
    /// `when` guard, checked after the pattern matches (and after any type
    /// binding is in scope). `None` = unconditional.
    pub guard: Option<Box<AstExpr>>,
    pub body: Box<AstStmt>,
    pub line: usize,
    pub col: usize,
    /// Exclusive end of the node's extent (see [`AstExpr::end_line`]).
    pub end_line: usize,
    pub end_col: usize,
}

/// Case pattern kinds (M1). `Const` covers plain constants AND ObjC object
/// literals (`@1`, `@"x"`, `@YES`) — value-vs-identity equality is decided at
/// lowering (pattern crate), not in the grammar.
#[derive(Debug, Clone)]
pub enum AstPattern {
    /// Compile-time constant or Tuzo object literal.
    Const(Box<AstExpr>),
    /// Dangling comparison against the switch subject (`case > 10:`,
    /// `case > 0 && < 100:`). Binary nodes carry an empty-Ident left operand
    /// as the subject placeholder; spliced at lowering.
    Cond(Box<AstExpr>),
    /// Type test + binding — `case NSString *s:`.
    Bind {
        ty: Box<AstType>,
        name: String,
        name_span: Option<cst::SourceSpan>,
    },
}

#[derive(Debug, Clone)]
pub enum AstStmtData {
    Expr(AstExpr),
    Compound(Vec<AstStmt>),
    If {
        cond: Box<AstExpr>,
        then: Box<AstStmt>,
        else_: Option<Box<AstStmt>>,
    },
    Switch {
        expr: Box<AstExpr>,
        body: Box<AstStmt>,
    },
    /// Pattern-dispatch switch (see AstStmtKind::SwitchPat). Flat arm list;
    /// lowered by the pattern crate before ARC.
    SwitchPat {
        expr: Box<AstExpr>,
        arms: Vec<AstArm>,
        has_default: bool,
        default_body: Option<Box<AstStmt>>,
    },
    Case {
        value: Box<AstExpr>,
        body: Box<AstStmt>,
    },
    Default(Box<AstStmt>),
    While {
        cond: Box<AstExpr>,
        body: Box<AstStmt>,
    },
    Do {
        body: Box<AstStmt>,
        cond: Box<AstExpr>,
    },
    For {
        init: Option<Box<AstStmt>>,
        cond: Option<Box<AstExpr>>,
        incr: Option<Box<AstExpr>>,
        body: Box<AstStmt>,
    },
    ForIn {
        var: Box<AstExpr>,
        binding_type: Option<Box<AstType>>,
        name_span: Option<cst::SourceSpan>,
        collection: Box<AstExpr>,
        body: Box<AstStmt>,
    },
    Return(Option<Box<AstExpr>>),
    Goto(String),
    Label(String),
    Throw(Option<Box<AstExpr>>),
    Try {
        try_block: Box<AstStmt>,
        catches: Vec<AstStmt>,
        finally_block: Option<Box<AstStmt>>,
    },
    Catch {
        param: CstParam,
        body: Box<AstStmt>,
    },
    Finally(Box<AstStmt>),
    Synchronized {
        lock: Box<AstExpr>,
        body: Box<AstStmt>,
    },
    Autoreleasepool(Box<AstStmt>),
    NoArc(Box<AstStmt>),
    /// `@defer { ... }` — consumed by the defer pass (pipeline Step 3.9),
    /// which splices the body into every exit of the enclosing block.
    Defer(Box<AstStmt>),
    Asm {
        is_volatile: bool,
        is_goto: bool,
        template: String,
        outputs: Vec<AstAsmOperand>,
        inputs: Vec<AstAsmOperand>,
        clobbers: Vec<String>,
        labels: Vec<String>,
        goto_targets: Option<Vec<String>>,
    },
    Decl(AstDecl),
    /// C23 statement attributes. `statement: None` is an attribute-declaration
    /// (`[[fallthrough]];`); `Some` is a statement prefixed by attributes.
    Attributed {
        attributes: Vec<CstAttributeGroup>,
        statement: Option<Box<AstStmt>>,
    },
}

#[derive(Debug, Clone)]
pub struct AstAsmOperand {
    pub name: Option<String>,
    pub constraint: String,
    pub expr: AstExpr,
}

// ─── Declaration kinds ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstDeclKind {
    Class,
    Method,
    Ivar,
    Property,
    Function,
    Variable,
    Protocol,
    Typedef,
    Struct,
    Union,
    Enum,
    Namespace,
    Asm,
    RawLine,
    ForwardClass,
}

#[derive(Debug, Clone)]
pub struct AstDecl {
    pub kind: AstDeclKind,
    pub name: Option<String>,
    pub line: usize,
    pub col: usize,
    /// Exclusive end of the node's extent (see [`AstExpr::end_line`]).
    pub end_line: usize,
    pub end_col: usize,
    pub data: AstDeclData,
    /// Raw `__attribute__((...))` spellings carried from CST.
    pub attributes: Vec<String>,
    /// C23 standard attribute groups carried from CST. Preserved verbatim;
    /// no standard attribute is interpreted yet.
    pub std_attributes: Vec<CstAttributeGroup>,
}

#[derive(Debug, Clone)]
pub enum AstDeclData {
    Class {
        cls_sym: Option<String>,
        super_name: Option<String>,
        /// Protocol names this class conforms to (`@interface X <P> ...`),
        /// resolved to FQN by the elaborator. Used by the checker's protocol
        /// conformance check (required methods must be implemented).
        protocols: Vec<String>,
        /// Declared generic type parameters in order (`@interface X<K, V>`
        /// → ["K", "V"]). Codegen uses them to pair each instantiation's
        /// type_args with the right Param sentinel (`/*K*/`, `/*V*/`) during
        /// monomorphization; the checker reads them from the symbol table.
        type_params: Vec<String>,
        /// Generic bounds: (type-param name, bound name) pairs from
        /// `@interface Box<T : Greetable>`. Consumed by the checker's
        /// instantiation-point conformance check; codegen ignores them —
        /// bounds produce no C (zero codegen, checker-only feature).
        type_bounds: Vec<(String, String)>,
        methods: Vec<AstDecl>,
        ivars: Vec<AstDecl>,
        properties: Vec<AstDecl>,
        impl_vars: Vec<AstDecl>,
        is_implementation: bool,
        /// True for a category (`@implementation Dog (Tricks)`). A category
        /// implementation must NOT claim class ownership (R2): its TU emits
        /// only the method definitions, never the strong class metadata —
        /// otherwise linking owner + category TUs fails with duplicate
        /// symbols (probes/xcat P0). See docs/plans/categories_protocol_plan.md D1.
        is_category: bool,
    },
    Method {
        method_sym: Option<String>,
        is_class_method: bool,
        access: Option<cst::MethodAccess>,
        origin: Option<cst::DeclarationOrigin>,
        return_type: Option<Box<AstType>>,
        params: Option<Box<CstParam>>,
        has_variadic: bool,
        /// Typed named method variadic tail, separate from fixed selector params.
        typed_variadic: Option<AstTypedVariadicParam>,
        body: Option<Box<AstStmt>>,
        /// Trailing `throws` / `throws(T)` annotation from the declaration.
        /// `None` = not annotated; `Some(T)` = `throws(T)`; `Some(void)` = bare
        /// `throws` ("declared to throw, type unstated"). Compile-time only
        /// (checker reconciles it against `@throw` stmts) — never emitted to C.
        throws: Option<Box<AstType>>,
        /// `async` return-type modifier (docs/plans/async_nptask_plan.md): set when
        /// the declaration is spelled `async NPTask<T>`.
        async_marker: bool,
    },
    Ivar {
        ivar_sym: Option<String>,
        /// The declared name's own span, when the parser stamped one. An
        /// `autotype` ivar is gone from the type after deduction, and the
        /// editor's `*` inlay needs the name, not the declaration's start.
        name_span: Option<cst::SourceSpan>,
        ivar_type: Option<Box<AstType>>,
        access: Option<cst::MethodAccess>,
        origin: Option<cst::DeclarationOrigin>,
        is_weak: bool,
        /// Default-value expression from the declaration (`autotype _value = 41;`).
        /// Codegen runs it on the freshly allocated zeroed instance.
        initializer: Option<Box<AstExpr>>,
    },
    Property {
        prop_sym: Option<String>,
        prop_type: Option<Box<AstType>>,
        getter: Option<String>,
        setter: Option<String>,
        is_readonly: bool,
        is_weak: bool,
        is_assign: bool,
        is_retain: bool,
        is_copy: bool,
        is_nonatomic: bool,
        is_dynamic: bool,
    },
    Function {
        func_sym: Option<String>,
        return_type: Option<Box<AstType>>,
        params: Option<Box<CstParam>>,
        param_array_bounds: Vec<(usize, AstExpr)>,
        body: Option<Box<AstStmt>>,
        has_variadic: bool,
        /// Typed named function variadic tail, separate from fixed parameters.
        typed_variadic: Option<AstTypedVariadicParam>,
        is_static: bool,
        is_inline: bool,
        is_extern: bool,
        name_line: usize,
        name_col: usize,
        /// Trailing `throws` / `throws(T)` annotation from the declaration.
        /// `None` = not annotated; `Some(T)` = `throws(T)`; `Some(void)` = bare
        /// `throws` ("declared to throw, type unstated"). Compile-time only —
        /// never emitted to C.
        throws: Option<Box<AstType>>,
        /// `async` return-type modifier: the signature keeps the real
        /// `NPTask<T>` type and this flag marks it suspending. Compile-time
        /// metadata only — the emitted C signature is just `T` (the async M2
        /// driver already returns `T`).
        async_marker: bool,
    },
    Variable {
        name_span: Option<cst::SourceSpan>,
        var_type: Option<Box<AstType>>,
        init: Option<Box<AstExpr>>,
        is_static: bool,
        is_extern: bool,
        is_const: bool,
        /// C23 `constexpr` object (6.7.1). Implies `is_const`; codegen re-emits
        /// the specifier so the generated C keeps constant-expression semantics.
        is_constexpr: bool,
        is_block_qual: bool,
        is_weak: bool,
        next: Option<Box<AstDecl>>,
    },
    Typedef {
        aliased_type: Option<Box<AstType>>,
        struct_fields: Vec<AstDecl>,
        alias_span: Option<cst::SourceSpan>,
    },
    Aggregate {
        fields: Vec<AstDecl>,
        /// `union U { ... }` vs `struct U { ... }`. The CST carries this,
        /// but the AST used to drop it, so codegen emitted every aggregate as
        /// `struct` — and a `union U2 u;` *use* then mismatched its own
        /// definition. Must survive to codegen.
        is_union: bool,
        /// `struct S;` forward declaration; `_Atomic(S)` must reject it.
        is_forward: bool,
    },
    Enum {
        members: Vec<String>,
        values: Vec<AstExpr>,
        initializers: Vec<Option<AstExpr>>,
        /// C23 standard attribute groups written after each enumerator,
        /// aligned with `members`. Suffix-only: the grammar has no position
        /// before an enumerator identifier.
        member_std_attributes: Vec<Vec<CstAttributeGroup>>,
        /// C23 fixed underlying type (6.7.3.3). It decides the enumerators'
        /// type and the enumeration's ABI (size/alignment), so it must survive
        /// to codegen instead of being dropped as enum spelling.
        underlying: Option<Box<AstType>>,
        underlying_line: usize,
        underlying_col: usize,
        underlying_end_line: usize,
        underlying_end_col: usize,
        is_forward: bool,
    },
    Namespace(Vec<AstDecl>),
    ForwardClass {
        names: Vec<String>,
    },
    /// A `@protocol P <Parents>` declaration. Carries what the codegen needs
    /// to emit the static `NPProtocol` metadata (D5.2,
    /// docs/plans/categories_protocol_plan.md): parent names, required/optional
    /// selector names in declaration order, plus typed declarations for dispatch.
    Protocol {
        parents: Vec<String>,
        required_methods: Vec<String>,
        optional_methods: Vec<String>,
        methods: Vec<AstDecl>,
    },
    Asm {
        is_volatile: bool,
        is_goto: bool,
        template: String,
        outputs: Vec<AstAsmOperand>,
        inputs: Vec<AstAsmOperand>,
        clobbers: Vec<String>,
        labels: Vec<String>,
    },
    /// A raw C line passed through verbatim (e.g. `#pragma mark - Foo`).
    RawLine(String),
    StaticAssert {
        text: String,
        condition: Box<AstExpr>,
    },
}

// ─── Translation unit ───────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct AstUnit {
    pub decls: Vec<AstDecl>,
    pub filename: String,
    pub unit_id: Option<cst::UnitId>,
    pub unit_packages: std::collections::HashMap<cst::UnitId, Option<String>>,
    /// Every `@namespace` block of the translation unit, in source order.
    ///
    /// The declarations inside one are lifted into [`AstUnit::decls`] under
    /// their qualified names (see [`AstNamespace`]) — this is the block's own
    /// declaration, which the flat stream has no room for.
    pub namespaces: Vec<AstNamespace>,
    /// Every `@using` declaration of the translation unit, in source order.
    ///
    /// The binder folds these into its symbol table's `using_list` and the
    /// elaborator drops them, so a name the compiler resolves *through* one had
    /// nothing left in the AST to answer from: `@using Alias = A::Player;` made
    /// `Alias` mean that class to the compiler and nothing at all to the editor.
    /// Recorded here for the same reason [`AstNamespace`] is — a list no pass
    /// reads cannot hide a declaration from one, and the `fqn`/`alias` pair is
    /// exactly what the binder resolved with.
    pub usings: Vec<AstUsing>,
}

/// A `@namespace` block, kept for the consumers that need the source structure
/// the compiler itself drops.
///
/// C has no namespaces, so the elaborator lifts a namespace's members into
/// [`AstUnit::decls`] as top-level declarations named `A::B::C` (codegen
/// mangles those into `A__B__C`). What is lost by that lift is *where* the
/// namespace was written — which the editor's outline, go-to-definition on a
/// namespace name and breadcrumbs all need, and which no other node carries.
///
/// This is the one fact recorded here rather than as a declaration, on purpose:
/// adding a wrapper node to `decls` would change what every lowering pass walks
/// (and a pass that forgot to recurse would silently skip everything inside a
/// namespace), while this list cannot hide a declaration from anyone.
#[derive(Debug, Clone)]
pub struct AstNamespace {
    /// Fully-qualified name, spelled the way the members of the block are
    /// prefixed (`A::B` for `@namespace B` inside `@namespace A`).
    pub name: String,
    /// Extent of the whole block — the `@namespace` line through
    /// `@endns` — in the shape [`AstDecl`] uses (1-based line, end
    /// exclusive; see `docs/plans/source_locations_debug_lsp_plan.md`).
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

/// One `@using` declaration, as written (see [`AstUnit::usings`]).
///
/// The two spellings are kept verbatim because the *policy* that turns them
/// into visible names — an alias, an imported short name, or a namespace
/// prefix — is the binder's, and a consumer that has to answer a query about
/// one should read the same pair the binder read rather than a second-hand
/// verdict. `@using` has no scope of its own: the binder folds every one of
/// them into a single flat list, so there is nothing here about where it was
/// written beyond the extent, which go-to-definition on the alias and a future
/// rename need.
#[derive(Debug, Clone)]
pub struct AstUsing {
    /// The fully-qualified name written on the right of the declaration: what
    /// an alias stands for, the class an import names, or the namespace prefix
    /// of `@using A;` / `@using A::B;`.
    pub fqn: String,
    /// The alias of `@using Alias = ...`; `None` for the forms that introduce a
    /// name from their own right-hand side instead.
    pub alias: Option<String>,
    /// Resolved alias target, including pointer levels and qualified names.
    pub resolved_type: Option<Box<AstType>>,
    /// Extent of the whole declaration — `@using` through `;` — in the shape
    /// [`AstDecl`] uses (1-based line, end exclusive).
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

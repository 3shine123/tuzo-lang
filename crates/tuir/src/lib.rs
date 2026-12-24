use std::fmt::{self, Write};

mod layout;
pub use layout::{aggregate_layout, type_size_align, DataModel, FieldLayout, Layout};
mod text;
pub use text::{parse_text, print_text, ParsedText, TextError};

pub type TypeId = usize;
pub type FunctionId = usize;
pub type BlockId = usize;
pub type ValueId = usize;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceOrigin {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub synthetic: bool,
}

impl SourceOrigin {
    pub fn new(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            synthetic: false,
        }
    }

    pub fn synthetic(file: impl Into<String>, line: u32, column: u32) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            synthetic: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Type {
    Void,
    I32,
    /// 64-bit integer. Introduced for the object-model globals (the vtable
    /// signature header and `size_t` metadata fields); value operations on it
    /// remain outside the current slices.
    I64,
    I8,
    Bool,
    /// C source scalar types (C1, `tuir 0.2`). They carry C kind/rank identity;
    /// width, alignment and plain-`char` signedness are resolved by an explicit
    /// target, never here. The machine `I8`/`I32`/`I64` above remain separate
    /// identities for the legacy/ABI slices.
    CChar,
    CSChar,
    CUChar,
    CShort,
    CUShort,
    CInt,
    CUInt,
    CLong,
    CULong,
    CLongLong,
    CULongLong,
    BitInt {
        bits: u32,
        unsigned: bool,
    },
    Nullptr,
    CFloat,
    CDouble,
    CLongDouble,
    Complex(TypeId),
    Pointer(TypeId),
    Block(FunctionType),
    /// C function pointer. It may appear as a struct field for layout only
    /// (`tuir_spec.md` §8.18): the builder rejects field access, and LLVM
    /// lowers every occurrence to `ptr`.
    Function(FunctionType),
    /// C `struct` or `union` (`tuir 0.8`, C3d, `tuir_spec.md` §8.20). `packed`
    /// and `align` carry the declaration's layout modifiers; the authoritative
    /// offsets come from `layout::aggregate_layout`, never from field order.
    Struct {
        name: String,
        is_union: bool,
        packed: bool,
        align: Option<u64>,
        fields: Vec<StructField>,
    },
    /// Fixed-length C array (`tuir 0.5`, C3a). Admitted in C3a only as a
    /// struct field: it supplies layout for header aggregates such as
    /// `struct stat` (`__int64_t st_qspare[2]`). Array objects, decay and
    /// subscripting remain outside the slice (C3b).
    Array {
        element: TypeId,
        length: u64,
    },
    /// Darwin arm64 or Linux AArch64 `va_list` object and its loaded cursor
    /// (C4c, `tuir 0.9`).
    VaList,
    /// C11 `_Atomic T` object storage (C5c, `tuir 0.11`). It is an object type
    /// only: `alloca` and global storage may hold it, it is addressed as
    /// `ptr<atomic<T>>`, and only the `atomic.*` instructions reach it. It is
    /// never an SSA value, signature parameter/result, array element or struct
    /// member. Size and natural alignment equal the contained type's.
    Atomic(TypeId),
    /// A declared-but-unmodeled struct tag (C2d, `tuir 0.4`). It carries the C
    /// tag identity only: no layout, no size. The type is legal solely as a
    /// pointer pointee (`ptr<opaque "FILE">`), matching C's incomplete-type
    /// rule; by-value use is a verifier error.
    Opaque(String),
}

impl Type {
    pub fn vla_parameter_dimension(&self) -> Option<(TypeId, Option<i32>)> {
        let Type::Opaque(tag) = self else { return None };
        let payload = tag.strip_prefix("<vla-param-row:")?.strip_suffix('>')?;
        if let Some((element, length)) = payload.split_once(':') {
            Some((element.parse().ok()?, Some(length.parse().ok()?)))
        } else {
            Some((payload.parse().ok()?, None))
        }
    }

    /// Integer types over which C1 arithmetic and shifts are defined. `bool` is
    /// deliberately excluded: C `_Bool` does not take part in integer arithmetic
    /// before an explicit conversion.
    pub fn is_integer(&self) -> bool {
        self.is_c_integer() || self.is_machine_integer()
    }

    pub fn is_c_integer(&self) -> bool {
        matches!(
            self,
            Type::CChar
                | Type::CSChar
                | Type::CUChar
                | Type::CShort
                | Type::CUShort
                | Type::CInt
                | Type::CUInt
                | Type::CLong
                | Type::CULong
                | Type::CLongLong
                | Type::CULongLong
                | Type::BitInt { .. }
        )
    }

    pub fn is_machine_integer(&self) -> bool {
        matches!(self, Type::I8 | Type::I32 | Type::I64)
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Type::CFloat | Type::CDouble | Type::CLongDouble)
    }

    /// Statically known signedness for signedness-specific integer operations.
    /// `c_char` is target-resolved and therefore deliberately `None`; machine
    /// integers are signed by definition.
    pub fn signed_integer(&self) -> Option<bool> {
        match self {
            Type::I8 | Type::I32 | Type::I64 => Some(true),
            Type::CSChar | Type::CShort | Type::CInt | Type::CLong | Type::CLongLong => Some(true),
            Type::CUChar | Type::CUShort | Type::CUInt | Type::CULong | Type::CULongLong => {
                Some(false)
            }
            Type::BitInt { unsigned, .. } => Some(!unsigned),
            _ => None,
        }
    }

    pub fn is_unsigned_integer_kind(&self) -> bool {
        self.signed_integer() == Some(false)
    }

    pub fn text_name(&self) -> &'static str {
        match self {
            Type::Void => "void",
            Type::I32 => "i32",
            Type::I64 => "i64",
            Type::I8 => "i8",
            Type::Bool => "bool",
            Type::CChar => "c_char",
            Type::CSChar => "c_schar",
            Type::CUChar => "c_uchar",
            Type::CShort => "c_short",
            Type::CUShort => "c_ushort",
            Type::CInt => "c_int",
            Type::CUInt => "c_uint",
            Type::CLong => "c_long",
            Type::CULong => "c_ulong",
            Type::CLongLong => "c_longlong",
            Type::CULongLong => "c_ulonglong",
            Type::BitInt { .. } => "bitint",
            Type::Nullptr => "nullptr_t",
            Type::CFloat => "c_float",
            Type::CDouble => "c_double",
            Type::CLongDouble => "c_longdouble",
            Type::Complex(_) => "complex",
            Type::Pointer(_) => "ptr",
            Type::Block(_) => "block",
            Type::Function(_) => "func",
            Type::Struct { .. } => "struct",
            Type::Array { .. } => "array",
            Type::VaList => "va_list",
            Type::Atomic(_) => "atomic",
            Type::Opaque(_) => "opaque",
        }
    }
}

/// Target width in bits for the integer kinds a global initializer may target.
fn integer_bits(ty: &Type) -> Option<u32> {
    Some(match ty {
        Type::Bool | Type::I8 | Type::CChar | Type::CSChar | Type::CUChar => 8,
        Type::CShort | Type::CUShort => 16,
        Type::BitInt { bits, .. } => *bits,
        Type::I32 | Type::CInt | Type::CUInt => 32,
        Type::I64 | Type::CLong | Type::CULong | Type::CLongLong | Type::CULongLong => 64,
        _ => return None,
    })
}

/// A constant payload fits a width when it is representable either as the
/// signed or the unsigned value of that width; the stored bits are identical.
fn fits_integer_width(value: i128, bits: u32) -> bool {
    if bits >= 128 {
        return true;
    }
    let signed_min = -(1i128 << (bits - 1));
    let unsigned_max = (1i128 << bits) - 1;
    value >= signed_min && value <= unsigned_max
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntBinOp {
    Add,
    Sub,
    Mul,
    Sdiv,
    Udiv,
    Srem,
    Urem,
    Shl,
    Ashr,
    Lshr,
    And,
    Or,
    Xor,
}

impl IntBinOp {
    pub fn opcode(self) -> &'static str {
        match self {
            IntBinOp::Add => "add",
            IntBinOp::Sub => "sub",
            IntBinOp::Mul => "mul",
            IntBinOp::Sdiv => "sdiv",
            IntBinOp::Udiv => "udiv",
            IntBinOp::Srem => "srem",
            IntBinOp::Urem => "urem",
            IntBinOp::Shl => "shl",
            IntBinOp::Ashr => "ashr",
            IntBinOp::Lshr => "lshr",
            IntBinOp::And => "and",
            IntBinOp::Or => "or",
            IntBinOp::Xor => "xor",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntUnOp {
    Not,
    Neg,
}

impl IntUnOp {
    pub fn opcode(self) -> &'static str {
        match self {
            IntUnOp::Not => "not",
            IntUnOp::Neg => "ineg",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntCmpOp {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
    Ult,
    Ule,
    Ugt,
    Uge,
}

impl IntCmpOp {
    pub fn opcode(self) -> &'static str {
        match self {
            IntCmpOp::Eq => "cmp.eq",
            IntCmpOp::Ne => "cmp.ne",
            IntCmpOp::Slt => "cmp.slt",
            IntCmpOp::Sle => "cmp.sle",
            IntCmpOp::Sgt => "cmp.sgt",
            IntCmpOp::Sge => "cmp.sge",
            IntCmpOp::Ult => "cmp.ult",
            IntCmpOp::Ule => "cmp.ule",
            IntCmpOp::Ugt => "cmp.ugt",
            IntCmpOp::Uge => "cmp.uge",
        }
    }

    pub fn is_signed_order(self) -> bool {
        matches!(
            self,
            IntCmpOp::Slt | IntCmpOp::Sle | IntCmpOp::Sgt | IntCmpOp::Sge
        )
    }

    pub fn is_unsigned_order(self) -> bool {
        matches!(
            self,
            IntCmpOp::Ult | IntCmpOp::Ule | IntCmpOp::Ugt | IntCmpOp::Uge
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloatBinOp {
    Add,
    Sub,
    Mul,
    Div,
}

impl FloatBinOp {
    pub fn opcode(self) -> &'static str {
        match self {
            FloatBinOp::Add => "fadd",
            FloatBinOp::Sub => "fsub",
            FloatBinOp::Mul => "fmul",
            FloatBinOp::Div => "fdiv",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloatCmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl FloatCmpOp {
    pub fn opcode(self) -> &'static str {
        match self {
            FloatCmpOp::Eq => "fcmp.eq",
            FloatCmpOp::Ne => "fcmp.ne",
            FloatCmpOp::Lt => "fcmp.lt",
            FloatCmpOp::Le => "fcmp.le",
            FloatCmpOp::Gt => "fcmp.gt",
            FloatCmpOp::Ge => "fcmp.ge",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct StructField {
    /// Empty for an anonymous member: an inline struct/union whose members are
    /// promoted into the enclosing aggregate (`tuir 0.8`).
    pub name: String,
    pub ty: TypeId,
    /// C bit-field width (`tuir 0.8`). `Some(0)` is an unnamed zero-width
    /// alignment bit-field.
    pub bit_width: Option<u64>,
    /// Field-level `_Alignas` / `alignas(N)` (`tuir 0.8`).
    pub align: Option<u64>,
}

impl StructField {
    pub fn new(name: impl Into<String>, ty: TypeId) -> Self {
        Self {
            name: name.into(),
            ty,
            bit_width: None,
            align: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ResultOwnership {
    #[default]
    Unspecified,
    Retained,
    NotRetained,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
    pub result_ownership: ResultOwnership,
    /// C `...`: calls may append extra operands after `params`, each already in
    /// its default-argument-promoted form. Variadic definitions, indirect
    /// calls and variadic function pointers are represented by the C4c slice.
    pub variadic: bool,
}

impl ResultOwnership {
    pub fn merge(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Unspecified, explicit) | (explicit, Self::Unspecified) => Some(explicit),
            (left, right) if left == right => Some(left),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValueKind {
    Parameter {
        function: FunctionId,
        index: usize,
        noalias: bool,
    },
    BlockParameter {
        function: FunctionId,
        block: BlockId,
        index: usize,
    },
    Instruction {
        function: FunctionId,
        block: BlockId,
        index: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Value {
    pub ty: TypeId,
    pub kind: ValueKind,
    pub origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operand {
    Value(ValueId),
    I32(i32),
    Bool(bool),
}

/// Read-modify-write operation of `atomic.rmw` (C5c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomicOrder {
    Relaxed,
    Acquire,
    Release,
    AcqRel,
    SeqCst,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtomicFenceScope {
    System,
    SingleThread,
}

impl AtomicOrder {
    pub fn llvm_name(self) -> &'static str {
        match self {
            Self::Relaxed => "monotonic",
            Self::Acquire => "acquire",
            Self::Release => "release",
            Self::AcqRel => "acq_rel",
            Self::SeqCst => "seq_cst",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtomicRmwOp {
    Xchg,
    Add,
    Sub,
    And,
    Or,
    Xor,
}

impl AtomicRmwOp {
    pub fn text_name(self) -> &'static str {
        match self {
            AtomicRmwOp::Xchg => "xchg",
            AtomicRmwOp::Add => "add",
            AtomicRmwOp::Sub => "sub",
            AtomicRmwOp::And => "and",
            AtomicRmwOp::Or => "or",
            AtomicRmwOp::Xor => "xor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcLocalOp {
    Acquire,
    Release,
    Transfer,
}

impl ArcLocalOp {
    pub fn mnemonic(self) -> &'static str {
        match self {
            Self::Acquire => "arc.acquire",
            Self::Release => "arc.release",
            Self::Transfer => "arc.transfer",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArcSlotOp {
    Init(Operand),
    ReplaceOwned(Operand),
    ReplaceBorrowed(Operand),
    Drop,
    Transfer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArcFieldOp {
    ReplaceOwned(Operand),
    ReplaceBorrowed(Operand),
    Drop,
}

impl ArcSlotOp {
    pub fn mnemonic(&self) -> &'static str {
        match self {
            Self::Init(_) => "arc.slot.init",
            Self::ReplaceOwned(_) => "arc.slot.replace_owned",
            Self::ReplaceBorrowed(_) => "arc.slot.replace_borrowed",
            Self::Drop => "arc.slot.drop",
            Self::Transfer => "arc.slot.transfer",
        }
    }

    pub fn value(&self) -> Option<&Operand> {
        match self {
            Self::Init(value) | Self::ReplaceOwned(value) | Self::ReplaceBorrowed(value) => {
                Some(value)
            }
            Self::Drop | Self::Transfer => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Instruction {
    ArcLocal {
        op: ArcLocalOp,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    ArcSlot {
        address: Operand,
        op: ArcSlotOp,
        origin: Option<SourceOrigin>,
    },
    ArcField {
        address: Operand,
        op: ArcFieldOp,
        origin: Option<SourceOrigin>,
    },
    IntConvert {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    /// `int.const %tN, [-]DECIMAL` — the decimal payload is preserved verbatim
    /// so range checks and target rounding happen only in the target-aware
    /// stage.
    IntConst {
        result: ValueId,
        ty: TypeId,
        value: String,
        origin: Option<SourceOrigin>,
    },
    /// `float.const %tN, DECIMAL_FLOAT` — finite decimal payload, preserved
    /// until the target-aware stage parses it in the target format.
    FloatConst {
        result: ValueId,
        ty: TypeId,
        value: String,
        origin: Option<SourceOrigin>,
    },
    CheckedInt {
        result: ValueId,
        op: IntBinOp,
        address: Operand,
        lhs: Operand,
        rhs: Operand,
        volatile: bool,
        origin: Option<SourceOrigin>,
    },
    IntBin {
        result: ValueId,
        op: IntBinOp,
        lhs: Operand,
        rhs: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    IntUn {
        result: ValueId,
        op: IntUnOp,
        value: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    IntCmp {
        result: ValueId,
        op: IntCmpOp,
        lhs: Operand,
        rhs: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    FloatBin {
        result: ValueId,
        op: FloatBinOp,
        lhs: Operand,
        rhs: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    FloatNeg {
        result: ValueId,
        value: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    FloatCmp {
        result: ValueId,
        op: FloatCmpOp,
        lhs: Operand,
        rhs: Operand,
        ty: Option<TypeId>,
        origin: Option<SourceOrigin>,
    },
    FpConvert {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    IntToFloat {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    FloatToInt {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    FloatToBool {
        result: ValueId,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    SizeOf {
        result: ValueId,
        source: TypeId,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    AlignOf {
        result: ValueId,
        source: TypeId,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    Add {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    CompareEq {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    CompareLt {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Sub {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Mul {
        result: ValueId,
        lhs: Operand,
        rhs: Operand,
        origin: Option<SourceOrigin>,
    },
    Alloca {
        result: ValueId,
        element: TypeId,
        align: Option<u64>,
        origin: Option<SourceOrigin>,
    },
    StackSave {
        result: ValueId,
        origin: Option<SourceOrigin>,
    },
    StackRestore {
        token: Operand,
        origin: Option<SourceOrigin>,
    },
    ArrayAlloca {
        result: ValueId,
        element: TypeId,
        count: Operand,
        align: Option<u64>,
        origin: Option<SourceOrigin>,
    },
    Load {
        volatile: bool,
        result: ValueId,
        address: Operand,
        origin: Option<SourceOrigin>,
    },
    Store {
        volatile: bool,
        address: Operand,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    /// Reads a C bit-field (`tuir 0.8`). `address` points at the byte that
    /// holds the field's first bit (its layout offset), `bit_offset` is that
    /// bit's 0-7 position inside the byte regardless of the declared width, and
    /// `ty` is the declared integer type. The backend performs byte-oriented
    /// loads, so no alignment of the storage unit is assumed.
    /// start (the field's layout offset), `bit_offset` is the first bit inside
    /// that unit, and `ty` is the declared integer type. The backend performs
    /// byte-oriented loads, so no alignment of the unit is assumed.
    BitfieldLoad {
        result: ValueId,
        address: Operand,
        ty: TypeId,
        bit_offset: u32,
        bit_width: u32,
        signed: bool,
        origin: Option<SourceOrigin>,
    },
    /// Writes a C bit-field (`tuir 0.8`), preserving every bit outside
    /// `[bit_offset, bit_offset + bit_width)`.
    BitfieldStore {
        address: Operand,
        value: Operand,
        ty: TypeId,
        bit_offset: u32,
        bit_width: u32,
        origin: Option<SourceOrigin>,
    },
    GlobalAddress {
        result: ValueId,
        global: usize,
        origin: Option<SourceOrigin>,
    },
    FieldAddress {
        result: ValueId,
        base: Operand,
        field: usize,
        origin: Option<SourceOrigin>,
    },
    /// C array-to-pointer conversion (`tuir 0.6`, C3b): `address` points at an
    /// array object or array field, and the result points at its first element.
    /// This is the C decay rule, not a cast; it is inserted only where C
    /// converts. Array values are never loaded or stored.
    ArrayDecay {
        result: ValueId,
        address: Operand,
        origin: Option<SourceOrigin>,
    },
    NullPointer {
        result: ValueId,
        pointer: TypeId,
        origin: Option<SourceOrigin>,
    },
    PtrCast {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    PtrIntCast {
        result: ValueId,
        value: Operand,
        target: TypeId,
        origin: Option<SourceOrigin>,
    },
    PtrOffset {
        result: ValueId,
        base: Operand,
        index: Operand,
        origin: Option<SourceOrigin>,
    },
    Call {
        result: Option<ValueId>,
        function: FunctionId,
        args: Vec<Operand>,
        origin: Option<SourceOrigin>,
    },
    CallBlock {
        result: Option<ValueId>,
        callee: Operand,
        args: Vec<Operand>,
        origin: Option<SourceOrigin>,
    },
    FnAddress {
        result: ValueId,
        function: FunctionId,
        origin: Option<SourceOrigin>,
    },
    CallIndirect {
        result: Option<ValueId>,
        callee: Operand,
        args: Vec<Operand>,
        origin: Option<SourceOrigin>,
    },
    InlineAsm {
        result: Option<ValueId>,
        template: String,
        constraints: String,
        args: Vec<Operand>,
        side_effect: bool,
        origin: Option<SourceOrigin>,
    },
    VaStart {
        list: ValueId,
        origin: Option<SourceOrigin>,
    },
    VaArg {
        result: ValueId,
        list: ValueId,
        origin: Option<SourceOrigin>,
    },
    VaCopy {
        dst: ValueId,
        src: ValueId,
        origin: Option<SourceOrigin>,
    },
    VaEnd {
        list: ValueId,
        origin: Option<SourceOrigin>,
    },
    /// Plain initialization write to an `_Atomic` object (C5c). It is *not* an
    /// atomic operation: the caller guarantees the object is not shared yet
    /// (C 7.17.2.1). `address` is `ptr<atomic<T>>`, `value` is `T`.
    AtomicInit {
        volatile: bool,
        address: Operand,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    /// Atomic read of an `_Atomic` object; the result is `T`.
    AtomicLoad {
        volatile: bool,
        order: AtomicOrder,
        result: ValueId,
        address: Operand,
        origin: Option<SourceOrigin>,
    },
    AtomicFence {
        order: AtomicOrder,
        scope: AtomicFenceScope,
        origin: Option<SourceOrigin>,
    },
    /// Atomic write of an `_Atomic` object.
    AtomicStore {
        volatile: bool,
        order: AtomicOrder,
        address: Operand,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    /// Atomic read-modify-write; the result is the old value
    /// (`T`). Pointer add/sub take a `c_long` element step.
    AtomicRmw {
        volatile: bool,
        order: AtomicOrder,
        result: ValueId,
        op: AtomicRmwOp,
        address: Operand,
        value: Operand,
        origin: Option<SourceOrigin>,
    },
    /// Compare-exchange; failure writes the observed value back through `expected`.
    AtomicCmpXchg {
        volatile: bool,
        result: ValueId,
        weak: bool,
        success_order: AtomicOrder,
        failure_order: AtomicOrder,
        address: Operand,
        expected: Operand,
        desired: Operand,
        origin: Option<SourceOrigin>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Terminator {
    Return(Option<Operand>),
    Branch {
        condition: Operand,
        then_block: BlockId,
        then_args: Vec<Operand>,
        else_block: BlockId,
        else_args: Vec<Operand>,
    },
    Jump {
        target: BlockId,
        args: Vec<Operand>,
    },
    AsmGoto {
        template: String,
        constraints: String,
        args: Vec<Operand>,
        fallthrough: BlockId,
        targets: Vec<BlockId>,
    },
    Unreachable,
}

impl Function {
    pub fn link_name(&self) -> &str {
        self.external
            .as_ref()
            .map_or(&self.name, |symbol| &symbol.link_name)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Block {
    pub name: String,
    pub params: Vec<ValueId>,
    pub instructions: Vec<Instruction>,
    pub terminator: Option<Terminator>,
    pub origin: Option<SourceOrigin>,
    pub terminator_origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalSymbol {
    pub domain: String,
    pub link_name: String,
    pub calling_convention: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Function {
    pub external: Option<ExternalSymbol>,
    /// Definition linkage. `Weak` lets duplicate definitions merge at link
    /// time (object-model method bodies rely on this so a precompiled
    /// library's symbol and the owner TU's copy coalesce instead of
    /// colliding). `Internal` is module-private (block invoke thunks).
    pub linkage: Linkage,
    pub name: String,
    pub signature: FunctionType,
    pub params: Vec<ValueId>,
    pub blocks: Vec<Block>,
    pub origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Global {
    pub data: GlobalData,
    pub origin: Option<SourceOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GlobalData {
    /// Anonymous read-only byte blob (`data @gN bytes [...]`). Always
    /// internal; the only global form the pre-object-model slices used.
    Bytes(Vec<u8>),
    /// Darwin constant CFString, with the opaque object type as seen by C.
    CfString { ty: TypeId, text: String },
    /// Named global with an explicit type and relocatable initializer. The
    /// object-model slices need these for selector constants, uniform
    /// vtables and class metadata, whose initializers point at functions
    /// and other globals.
    Symbol(GlobalSymbol),
    /// Declaration-only reference to a global defined in another module
    /// (the precompiled runtime/Foundation library). It has no initializer
    /// and must not be emitted as a definition: taking its address resolves
    /// to the library's strong symbol at link time.
    Extern(ExternGlobal),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternGlobal {
    pub weak: bool,
    pub name: String,
    pub ty: TypeId,
    /// `_Thread_local` declaration (`tuir 0.7`): references use the TLS
    /// address intrinsic instead of a plain global address.
    pub thread_local: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlobalSymbol {
    pub name: String,
    pub ty: TypeId,
    pub linkage: Linkage,
    /// `_Thread_local` definition (`tuir 0.7`).
    pub thread_local: bool,
    pub align: Option<u64>,
    pub init: Vec<GlobalItem>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Linkage {
    Internal,
    External,
    Weak,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GlobalItem {
    I32(i32),
    I64(u64),
    I128(u128),
    /// IEEE-754 binary32 payload bits (`tuir 0.7`).
    F32(u32),
    /// IEEE-754 binary64 payload bits (`tuir 0.7`).
    F64(u64),
    /// IEEE-754 binary128 payload bits (`tuir 0.7`).
    F128(u128),
    /// x87 extended-precision payload bits (`tuir 0.36`).
    F80(u128),
    /// Zero-initialized value of whatever field or element this item lands on.
    Zero,
    Address(GlobalRef),
    /// Braced subobject initializer (`tuir 0.7`): array elements or struct
    /// fields in C order, validated recursively against the target type.
    Aggregate(Vec<GlobalItem>),
    Union {
        member: usize,
        value: Box<GlobalItem>,
    },
}

impl GlobalItem {
    pub fn contains_selected_union(&self) -> bool {
        match self {
            Self::Union { .. } => true,
            Self::Aggregate(items) => items.iter().any(Self::contains_selected_union),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalRef {
    Function(FunctionId),
    Global(usize),
}

impl Global {
    pub fn cfstring_type(&self) -> Option<TypeId> {
        match &self.data {
            GlobalData::CfString { ty, .. } => Some(*ty),
            _ => None,
        }
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.data {
            GlobalData::Bytes(bytes) => Some(bytes),
            GlobalData::Symbol(_) | GlobalData::Extern(_) | GlobalData::CfString { .. } => None,
        }
    }

    pub fn symbol(&self) -> Option<&GlobalSymbol> {
        match &self.data {
            GlobalData::Bytes(_) | GlobalData::CfString { .. } | GlobalData::Extern(_) => None,
            GlobalData::Symbol(symbol) => Some(symbol),
        }
    }

    pub fn extern_symbol(&self) -> Option<&ExternGlobal> {
        match &self.data {
            GlobalData::Extern(symbol) => Some(symbol),
            GlobalData::Bytes(_) | GlobalData::CfString { .. } | GlobalData::Symbol(_) => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Module {
    pub name: String,
    pub types: Vec<Type>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    pub constructors: Vec<(FunctionId, u32)>,
    pub destructors: Vec<(FunctionId, u32)>,
    /// Source-level names for definitions, keyed by function ID, never by ABI spelling.
    pub debug_names: std::collections::BTreeMap<FunctionId, String>,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifyError {
    pub function: Option<FunctionId>,
    pub block: Option<BlockId>,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.function, self.block) {
            (Some(function), Some(block)) => {
                write!(f, "function {function}, block {block}: {}", self.message)
            }
            (Some(function), None) => write!(f, "function {function}: {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

impl Module {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            types: Vec::new(),
            globals: Vec::new(),
            functions: Vec::new(),
            constructors: Vec::new(),
            destructors: Vec::new(),
            debug_names: Default::default(),
            values: Vec::new(),
        }
    }

    fn is_arc_pointer_type(&self, ty: TypeId) -> bool {
        let Some(Type::Pointer(pointee)) = self.types.get(ty) else {
            return false;
        };
        // Clang CGObjC.cpp EmitARCRetain needs an object reference, not a complete class layout.
        match self.types.get(*pointee) {
            Some(Type::Struct { .. }) => true,
            Some(Type::Opaque(name)) => name.starts_with("class "),
            _ => false,
        }
    }

    pub fn add_type(&mut self, ty: Type) -> TypeId {
        let id = self.types.len();
        self.types.push(ty);
        id
    }

    pub fn add_value(&mut self, value: Value) -> ValueId {
        let id = self.values.len();
        self.values.push(value);
        id
    }

    fn verify_types(&self, errors: &mut Vec<VerifyError>) {
        let mut seen = Vec::<Type>::new();
        for (type_id, ty) in self.types.iter().enumerate() {
            if seen.contains(ty) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("type {type_id} duplicates an earlier type"),
                });
            }
            seen.push(ty.clone());
            match ty {
                Type::BitInt { bits, unsigned }
                    if !((if *unsigned { 1 } else { 2 })..=64).contains(bits) =>
                {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("bitint type {type_id} has unsupported width {bits}"),
                    });
                }
                Type::Pointer(inner) if *inner >= type_id || *inner >= self.types.len() => {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("pointer type {type_id} must reference an earlier type"),
                    });
                }
                Type::Block(signature) => {
                    self.verify_signature(type_id, signature, false, errors);
                    // The Block ABI is not frozen (`tuir_spec.md` §8.22); the
                    // target rejects aggregate captures and signatures.
                    if signature
                        .params
                        .iter()
                        .chain(std::iter::once(&signature.result))
                        .any(|id| matches!(self.types.get(*id), Some(Type::Struct { .. })))
                    {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "block signature {type_id} cannot pass aggregates by value \
                                 (Block ABI is not frozen)"
                            ),
                        });
                    }
                }
                Type::Function(signature) => {
                    self.verify_signature(type_id, signature, false, errors);
                    for id in signature
                        .params
                        .iter()
                        .chain(std::iter::once(&signature.result))
                    {
                        if let Some(message) =
                            self.by_value_aggregate_error(&format!("signature {type_id}"), *id)
                        {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message,
                            });
                        }
                    }
                }
                Type::Struct {
                    name,
                    is_union,
                    packed: _,
                    align,
                    fields,
                } => {
                    if name.trim().is_empty() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("struct type {type_id} requires a name"),
                        });
                    }
                    if fields.is_empty() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("struct type {type_id} requires at least one field"),
                        });
                    }
                    if let Some(align) = align {
                        if !align.is_power_of_two() {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "struct type {type_id} alignment {align} is not a power of two"
                                ),
                            });
                        }
                    }
                    let mut field_names = std::collections::HashSet::new();
                    let last_field = fields.len().saturating_sub(1);
                    for (index, field) in fields.iter().enumerate() {
                        if field.name.trim().is_empty() {
                            // Unnamed bit-fields and anonymous members share the
                            // empty name; only the latter must be an aggregate.
                            if field.bit_width.is_none()
                                && !matches!(self.types.get(field.ty), Some(Type::Struct { .. }))
                            {
                                errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} anonymous member {} must be a struct or union",
                                        index
                                    ),
                                });
                            }
                        } else if !field_names.insert(&field.name) {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "struct type {type_id} repeats field `{}`",
                                    field.name
                                ),
                            });
                        }
                        if let Some(align) = field.align {
                            if !align.is_power_of_two() {
                                errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} field `{}` alignment {align} is not a power of two",
                                        field.name
                                    ),
                                });
                            }
                        }
                        let mut element = field.ty;
                        while let Some(Type::Array { element: inner, .. }) = self.types.get(element)
                        {
                            if *inner >= element {
                                break;
                            }
                            element = *inner;
                        }
                        // Clang CodeGenTypes.cpp, ConvertRecordDeclType: a record's
                        // identity may be reserved before its storage is resolved.
                        // Clang CGRecordLayoutBuilder.cpp, CGRecordLowering::accumulateFields: callback fields use pointer storage.
                        let forward_field = matches!(
                            self.types.get(element),
                            Some(Type::Pointer(_) | Type::Block(_))
                        ) || matches!(
                            self.types.get(field.ty),
                            Some(Type::Function(_))
                        ) || (field.ty >= type_id
                            && (self.is_native_record_storage(element)
                                || (element < type_id
                                    && element != field.ty
                                    && !matches!(
                                        self.types.get(element),
                                        Some(Type::Struct { name, .. }) if name.starts_with("@class ")
                                    ))));
                        if field.ty >= self.types.len() || (field.ty >= type_id && !forward_field) {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "struct type {type_id} field `{}` must reference an earlier type",
                                    field.name
                                ),
                            });
                            continue;
                        }
                        let field_ty = &self.types[field.ty];
                        if *field_ty == Type::Void {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "struct type {type_id} field `{}` cannot be void",
                                    field.name
                                ),
                            });
                        } else if matches!(field_ty, Type::Opaque(_)) {
                            errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "struct type {type_id} field `{}` requires a complete type",
                                    field.name
                                ),
                            });
                        }
                        if let Some(width) = field.bit_width {
                            let max_width = match field_ty {
                                Type::Bool => Some(1),
                                other => integer_bits(other),
                            };
                            match max_width {
                                None => errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} bit-field `{}` requires an integer type",
                                        field.name
                                    ),
                                }),
                                Some(bits) if width > bits as u64 => errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} bit-field `{}` width {width} exceeds its type",
                                        field.name
                                    ),
                                }),
                                Some(_) => {}
                            }
                            if width == 0 && !field.name.trim().is_empty() {
                                errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} zero-width bit-field `{}` cannot be named",
                                        field.name
                                    ),
                                });
                            }
                        }
                        if let Type::Array { length: 0, .. } = field_ty {
                            if *is_union {
                                errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "union type {type_id} cannot have a flexible array member"
                                    ),
                                });
                            } else if index != last_field {
                                errors.push(VerifyError {
                                    function: None,
                                    block: None,
                                    message: format!(
                                        "struct type {type_id} flexible array member `{}` must be the last field",
                                        field.name
                                    ),
                                });
                            }
                        }
                    }
                }
                Type::Opaque(name) => {
                    if name.trim().is_empty() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("opaque type {type_id} requires a name"),
                        });
                    }
                }
                Type::Atomic(inner) => {
                    if *inner >= type_id || *inner >= self.types.len() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "atomic type {type_id} must reference an earlier element type"
                            ),
                        });
                    } else if !self.atomic_element_supported(*inner) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "atomic type {type_id} requires a `_Bool`, C integer, or object pointer element"
                            ),
                        });
                    }
                }
                Type::Complex(element) => {
                    if *element >= type_id || !self.types.get(*element).is_some_and(Type::is_float)
                    {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "complex type {type_id} requires an earlier floating element type"
                            ),
                        });
                    }
                }
                Type::Array { element, .. } => {
                    if *element >= type_id || *element >= self.types.len() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "array type {type_id} must reference an earlier element type"
                            ),
                        });
                    } else {
                        match &self.types[*element] {
                            Type::Void => errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!("array type {type_id} cannot have a void element"),
                            }),
                            Type::Opaque(_) => errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "array type {type_id} requires a complete element type"
                                ),
                            }),
                            Type::Atomic(_) => errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "array type {type_id} cannot have an atomic element (C5c)"
                                ),
                            }),
                            // `Type::Function` is a storable function pointer in TUIR.
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        let mut names = std::collections::HashSet::new();
        for (function_id, function) in self.functions.iter().enumerate() {
            if !names.insert(&function.name) {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: format!("duplicate function name `{}`", function.name),
                });
            }
            if function.linkage == Linkage::Internal && function.external.is_some() {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "internal linkage applies only to definitions".into(),
                });
            }
            let external_c = function
                .external
                .as_ref()
                .is_some_and(|symbol| symbol.domain == "c" && symbol.calling_convention == "c");
            self.verify_signature(function_id, &function.signature, external_c, errors);
        }
        for (value_id, value) in self.values.iter().enumerate() {
            if value.ty >= self.types.len() {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} references missing type {}", value.ty),
                });
            } else if self.types[value.ty] == Type::Void {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot have void type"),
                });
            } else if self.types[value.ty] == Type::VaList
                && !matches!(value.kind, ValueKind::Instruction { function, block, index }
                    if matches!(self.functions.get(function)
                        .and_then(|f| f.blocks.get(block))
                        .and_then(|b| b.instructions.get(index)),
                        Some(Instruction::Load { result, .. }) if *result == value_id))
            {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot hold va_list storage by value"),
                });
            } else if matches!(self.types[value.ty], Type::Atomic(_)) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot hold atomic storage by value"),
                });
            } else if matches!(self.types[value.ty], Type::Opaque(_)) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot have an incomplete struct type"),
                });
            }
        }
        for (global_id, global) in self.globals.iter().enumerate() {
            match &global.data {
                GlobalData::Bytes(bytes) => {
                    if bytes.is_empty() || bytes.last() != Some(&0) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} bytes must be non-empty and NUL-terminated"
                            ),
                        });
                    }
                }
                GlobalData::CfString { ty, .. } => {
                    if !matches!(self.types.get(*ty), Some(Type::Opaque(name)) if name == "__CFString")
                    {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} CFString requires opaque __CFString type"
                            ),
                        });
                    }
                }
                GlobalData::Symbol(symbol) => self.verify_global_symbol(global_id, symbol, errors),
                GlobalData::Extern(symbol) => {
                    if symbol.name.is_empty() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("global {global_id} requires a link name"),
                        });
                    }
                    if symbol.ty >= self.types.len() {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} references missing type {}",
                                symbol.ty
                            ),
                        });
                    } else if self.types[symbol.ty] == Type::Void {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("global {global_id} cannot have void type"),
                        });
                    } else if matches!(self.types[symbol.ty], Type::Opaque(_)) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("global {global_id} requires a complete object type"),
                        });
                    } else if matches!(self.types[symbol.ty], Type::Atomic(_)) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} cannot declare an external atomic object (C5c)"
                            ),
                        });
                    }
                }
            }
        }
    }

    fn verify_global_symbol(
        &self,
        global_id: usize,
        symbol: &GlobalSymbol,
        errors: &mut Vec<VerifyError>,
    ) {
        if symbol.name.is_empty() {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!("global {global_id} requires a link name"),
            });
        }
        if let Some(align) = symbol.align {
            if !align.is_power_of_two() || align > (1 << 32) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} has invalid alignment {align}"),
                });
            }
        }
        let Some(ty) = self.types.get(symbol.ty) else {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!("global {global_id} references missing type {}", symbol.ty),
            });
            return;
        };
        match ty {
            Type::Void | Type::Opaque(_) => {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} requires a complete object type"),
                });
                return;
            }
            Type::Block(_) => {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} cannot have block type"),
                });
                return;
            }
            Type::Atomic(_) if symbol.thread_local => {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} cannot be an atomic thread-local (C5c)"),
                });
                return;
            }
            _ => {}
        }
        // A single `zero` initializes the whole object regardless of shape.
        if symbol.init.len() == 1 && matches!(symbol.init[0], GlobalItem::Zero) {
            return;
        }
        if let Type::Atomic(inner) = ty {
            // Static atomic storage initializes through `T`'s zero/constant
            // item; there is no atomic wrapper in the initializer model.
            if symbol.init.len() != 1 {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} requires exactly one initializer"),
                });
                return;
            }
            if let Err(reason) = self.verify_global_item(&symbol.init[0], *inner) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("global {global_id} initializer {reason}"),
                });
            }
            return;
        }
        if matches!(ty, Type::Struct { is_union: true, .. }) {
            if let [item @ GlobalItem::Union { .. }] = symbol.init.as_slice() {
                if let Err(reason) = self.verify_global_item(item, symbol.ty) {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("global {global_id} initializer {reason}"),
                    });
                }
                return;
            }
        }
        match ty {
            Type::Struct {
                fields, is_union, ..
            } => {
                // A union initializes its first member only; a struct lists
                // every field, with a flexible array member left as `zero`.
                let expected = if *is_union { 1 } else { fields.len() };
                if symbol.init.len() != expected {
                    let noun = if *is_union { "members" } else { "fields" };
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!(
                            "global {global_id} initializes {} of {} {noun}",
                            symbol.init.len(),
                            expected
                        ),
                    });
                    return;
                }
                for (item, field) in symbol.init.iter().zip(fields) {
                    if field.bit_width.is_some()
                        && !matches!(item, GlobalItem::Zero)
                        && !(field
                            .bit_width
                            .is_some_and(|width| (1..=64).contains(&width))
                            && !field.name.is_empty()
                            && matches!(item, GlobalItem::I32(_) | GlobalItem::I64(_)))
                    {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} cannot statically initialize bit-field `{}`",
                                field.name
                            ),
                        });
                        continue;
                    }
                    if matches!(
                        self.types.get(field.ty),
                        Some(Type::Array { length: 0, .. })
                    ) && !matches!(item, GlobalItem::Zero)
                    {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!(
                                "global {global_id} cannot statically initialize flexible array member `{}`",
                                field.name
                            ),
                        });
                        continue;
                    }
                    if let Err(reason) = self.verify_global_item(item, field.ty) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("global {global_id} field `{}` {reason}", field.name),
                        });
                    }
                }
            }
            Type::Array { element, length } => {
                if *length == 0 {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("global {global_id} cannot have a zero-length array type"),
                    });
                    return;
                }
                if symbol.init.len() as u64 != *length {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!(
                            "global {global_id} initializes {} of {} elements",
                            symbol.init.len(),
                            length
                        ),
                    });
                    return;
                }
                for item in &symbol.init {
                    if let Err(reason) = self.verify_global_item(item, *element) {
                        errors.push(VerifyError {
                            function: None,
                            block: None,
                            message: format!("global {global_id} element {reason}"),
                        });
                    }
                }
            }
            _ => {
                if symbol.init.len() != 1 {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("global {global_id} requires exactly one initializer"),
                    });
                    return;
                }
                if let Err(reason) = self.verify_global_item(&symbol.init[0], symbol.ty) {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("global {global_id} initializer {reason}"),
                    });
                }
            }
        }
    }

    fn verify_global_item(&self, item: &GlobalItem, ty: usize) -> Result<(), String> {
        let ty = self.atomic_element(ty).unwrap_or(ty);
        let Some(expected) = self.types.get(ty) else {
            return Err(format!("references missing type {ty}"));
        };
        match item {
            GlobalItem::Zero => Ok(()),
            GlobalItem::I32(value) => {
                if *expected == Type::Bool {
                    return if *value == 0 || *value == 1 {
                        Ok(())
                    } else {
                        Err("has a boolean initializer outside 0/1".into())
                    };
                }
                match integer_bits(expected) {
                    Some(bits) if fits_integer_width(i128::from(*value as i64), bits) => Ok(()),
                    Some(bits) => Err(format!(
                        "has an integer initializer outside the {bits}-bit range"
                    )),
                    None => Err("requires an integer field".into()),
                }
            }
            GlobalItem::I64(value) if *expected == Type::Bool => {
                if *value <= 1 {
                    Ok(())
                } else {
                    Err("has a boolean initializer outside 0/1".into())
                }
            }
            GlobalItem::I64(value) => match integer_bits(expected) {
                Some(bits) if fits_integer_width(i128::from(*value as i64), bits) => Ok(()),
                Some(bits) => Err(format!(
                    "has an integer initializer outside the {bits}-bit range"
                )),
                None => Err("requires an integer field".into()),
            },
            GlobalItem::I128(value) => match integer_bits(expected) {
                Some(bits) if fits_integer_width(*value as i128, bits) => Ok(()),
                Some(bits) => Err(format!(
                    "has an integer initializer outside the {bits}-bit range"
                )),
                None => Err("requires an integer field".into()),
            },
            GlobalItem::F32(bits) => {
                if !f32::from_bits(*bits).is_finite() {
                    return Err("has a non-finite f32 initializer".into());
                }
                if *expected == Type::CFloat {
                    Ok(())
                } else {
                    Err("requires a c_float field".into())
                }
            }
            GlobalItem::F64(bits) => {
                if !f64::from_bits(*bits).is_finite() {
                    return Err("has a non-finite f64 initializer".into());
                }
                if matches!(expected, Type::CDouble | Type::CLongDouble) {
                    Ok(())
                } else {
                    Err("requires a c_double or c_longdouble field".into())
                }
            }
            GlobalItem::F128(bits) => {
                if (bits >> 112) & 0x7fff == 0x7fff {
                    return Err("has a non-finite f128 initializer".into());
                }
                if *expected == Type::CLongDouble {
                    Ok(())
                } else {
                    Err("requires a c_longdouble field".into())
                }
            }
            GlobalItem::F80(bits) => {
                let exponent = (bits >> 64) & 0x7fff;
                if bits >> 80 != 0 || exponent == 0x7fff
                    || ((bits >> 63) & 1 != 0) != (exponent != 0)
                {
                    return Err("has an invalid or non-finite f80 initializer".into());
                }
                if *expected == Type::CLongDouble {
                    Ok(())
                } else {
                    Err("requires a c_longdouble field".into())
                }
            }
            GlobalItem::Address(GlobalRef::Function(function)) => {
                if *function >= self.functions.len() {
                    Err("references a missing function".into())
                } else if matches!(expected, Type::Pointer(_) | Type::Function(_)) {
                    Ok(())
                } else {
                    Err("requires a function or pointer field".into())
                }
            }
            GlobalItem::Address(GlobalRef::Global(global)) => {
                let Some(target) = self.globals.get(*global) else {
                    return Err("references a missing global".into());
                };
                let Type::Pointer(element) = expected else {
                    return Err("requires a pointer field".into());
                };
                let target_ty = match &target.data {
                    GlobalData::Symbol(symbol) => Some(symbol.ty),
                    GlobalData::Extern(symbol) => Some(symbol.ty),
                    GlobalData::CfString { ty, .. } => Some(*ty),
                    GlobalData::Bytes(_) => None,
                };
                match target_ty {
                    Some(target_ty)
                        if matches!(self.types.get(target_ty), Some(Type::Atomic(_))) =>
                    {
                        Err(
                            "cannot save an atomic object address in a global initializer (C5c)"
                                .into(),
                        )
                    }
                    Some(target_ty) if target_ty == *element => Ok(()),
                    Some(target_ty)
                        if matches!(
                            self.types.get(target_ty),
                            Some(Type::Array { element: inner, .. }) if inner == element
                        ) =>
                    {
                        Ok(())
                    }
                    // `void *` and `char *`/`i8 *` may address any object
                    // (C 6.5p7); object metadata models generic pointers this
                    // way, so this arm covers both byte and typed targets.
                    _ if matches!(
                        self.types.get(*element),
                        Some(Type::Void | Type::CChar | Type::CSChar | Type::CUChar | Type::I8)
                    ) =>
                    {
                        Ok(())
                    }
                    _ => Err("has an incompatible global address initializer".into()),
                }
            }
            GlobalItem::Union { member, value } => {
                let Type::Struct {
                    fields,
                    is_union: true,
                    ..
                } = expected
                else {
                    return Err("requires a union object".into());
                };
                let field = fields
                    .get(*member)
                    .ok_or("references a missing union member")?;
                if field
                    .bit_width
                    .is_some_and(|width| field.name.is_empty() || !(1..=64).contains(&width))
                {
                    return Err("references an unnamed bit-field".into());
                }
                if field.bit_width.is_some()
                    && !matches!(
                        value.as_ref(),
                        GlobalItem::Zero | GlobalItem::I32(_) | GlobalItem::I64(_)
                    )
                {
                    return Err("requires an integer bit-field initializer".into());
                }
                self.verify_global_item(value, field.ty)
            }
            GlobalItem::Aggregate(items) => match expected {
                Type::Complex(component) => {
                    let [real, imaginary] = items.as_slice() else {
                        return Err("requires exactly two complex components".into());
                    };
                    self.verify_global_item(real, *component)?;
                    self.verify_global_item(imaginary, *component)
                }
                Type::Struct {
                    fields, is_union, ..
                } => {
                    // Mirror the top-level rule: a union initializes its first
                    // member only; a struct lists every field.
                    let expected_len = if *is_union { 1 } else { fields.len() };
                    if items.len() != expected_len {
                        let noun = if *is_union { "members" } else { "fields" };
                        return Err(format!(
                            "initializes {} of {} {noun}",
                            items.len(),
                            expected_len
                        ));
                    }
                    for (item, field) in items.iter().zip(fields) {
                        if field.bit_width.is_some()
                            && !matches!(item, GlobalItem::Zero)
                            && !(field
                                .bit_width
                                .is_some_and(|width| (1..=64).contains(&width))
                                && !field.name.is_empty()
                                && matches!(item, GlobalItem::I32(_) | GlobalItem::I64(_)))
                        {
                            return Err(format!(
                                "cannot statically initialize bit-field `{}`",
                                field.name
                            ));
                        }
                        if matches!(
                            self.types.get(field.ty),
                            Some(Type::Array { length: 0, .. })
                        ) && !matches!(item, GlobalItem::Zero)
                        {
                            return Err(format!(
                                "cannot statically initialize flexible array member `{}`",
                                field.name
                            ));
                        }
                        self.verify_global_item(item, field.ty)
                            .map_err(|reason| format!("member `{}` {reason}", field.name))?;
                    }
                    Ok(())
                }
                Type::Array { element, length } => {
                    if items.len() as u64 != *length {
                        return Err(format!(
                            "initializes {} of {} elements",
                            items.len(),
                            length
                        ));
                    }
                    for item in items {
                        self.verify_global_item(item, *element)?;
                    }
                    Ok(())
                }
                _ => Err("requires an aggregate field".into()),
            },
        }
    }

    fn is_native_record_storage(&self, id: usize) -> bool {
        if !matches!(self.types.get(id), Some(Type::Struct { .. })) {
            return false;
        }
        // Forward native storage must not lead into a class by value. Cycles
        // are checked separately, including those involving earlier fields.
        let mut pending = vec![id];
        let mut visited = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            match self.types.get(id) {
                Some(Type::Struct { name, fields, .. }) if !name.starts_with("@class ") => {
                    pending.extend(fields.iter().map(|field| field.ty));
                }
                Some(Type::Array { element, .. }) => pending.push(*element),
                Some(Type::Struct { .. }) | None => return false,
                _ => {}
            }
        }
        true
    }

    // Clang SemaDecl.cpp, Sema::CheckFieldDecl: a field (or its array
    // element) must have complete storage. In TUIR, check the entire
    // by-value graph before any recursive storage queries; TypeIds are
    // identities, not a topological order. Pointer-like types are leaves.
    fn cyclic_storage_type(&self) -> Option<usize> {
        #[derive(Clone, Copy, PartialEq)]
        enum State {
            Unseen,
            Active,
            Done,
        }

        let mut states = vec![State::Unseen; self.types.len()];
        for root in 0..self.types.len() {
            if states[root] != State::Unseen {
                continue;
            }
            let mut pending = vec![(root, 0usize)];
            while let Some((id, edge)) = pending.pop() {
                if states[id] == State::Unseen {
                    states[id] = State::Active;
                }
                let child = match &self.types[id] {
                    Type::Struct { fields, .. } => fields.get(edge).map(|field| field.ty),
                    Type::Array { element, .. } | Type::Atomic(element) if edge == 0 => Some(*element),
                    _ => None,
                };
                if let Some(child) = child {
                    pending.push((id, edge + 1));
                    let Some(state) = states.get(child) else {
                        continue;
                    };
                    match state {
                        State::Active => return Some(child),
                        State::Done => {}
                        State::Unseen => pending.push((child, 0)),
                    }
                } else {
                    states[id] = State::Done;
                }
            }
        }
        None
    }

    pub fn contains_flexible_array(&self, id: usize) -> bool {
        let mut pending = vec![id];
        let mut visited = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            match self.types.get(id) {
                Some(Type::Array { length: 0, .. }) => return true,
                Some(Type::Array { element, .. }) => pending.push(*element),
                Some(Type::Struct { fields, .. }) => {
                    pending.extend(fields.iter().map(|field| field.ty));
                }
                _ => {}
            }
        }
        false
    }

    /// Whether an aggregate occupies at least one byte. Only zero-width
    /// bit-fields and zero-length arrays are storage-less, so this matches the
    /// layout engine without needing a target data model.
    fn type_has_storage(&self, id: usize) -> bool {
        match self.types.get(id) {
            Some(Type::Struct { fields, .. }) => fields
                .iter()
                .any(|field| field.bit_width != Some(0) && self.type_has_storage(field.ty)),
            Some(Type::Array { element, length }) => *length > 0 && self.type_has_storage(*element),
            Some(Type::Void) | None => false,
            Some(_) => true,
        }
    }

    /// Rejects by-value aggregate parameters/results that have no defined C
    /// passing semantics (`tuir_spec.md` §8.22).
    fn by_value_aggregate_error(&self, label: &str, id: usize) -> Option<String> {
        if !matches!(self.types.get(id), Some(Type::Struct { .. })) {
            return None;
        }
        if self.contains_flexible_array(id) {
            return Some(format!(
                "{label} cannot pass aggregate {id} by value: it contains a flexible array member"
            ));
        }
        if !self.type_has_storage(id) {
            return Some(format!(
                "{label} cannot pass aggregate {id} by value: it has no storage"
            ));
        }
        None
    }

    fn verify_signature(
        &self,
        owner: usize,
        signature: &FunctionType,
        external_c: bool,
        errors: &mut Vec<VerifyError>,
    ) {
        if signature.result_ownership != ResultOwnership::Unspecified {
            let is_object_pointer = matches!(
                self.types.get(signature.result).and_then(|ty| match ty {
                    Type::Pointer(pointee) => self.types.get(*pointee),
                    _ => None,
                }),
                Some(Type::Struct { name, .. }) if name.starts_with("@class ") || name == "@NPClass"
            );
            if !is_object_pointer {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!(
                        "signature {owner} result ownership requires a Tuzo object pointer result"
                    ),
                });
            }
        }
        for parameter in &signature.params {
            if *parameter >= self.types.len() {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!(
                        "signature {owner} references missing parameter type {parameter}"
                    ),
                });
            } else if self.types[*parameter] == Type::Void {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("signature {owner} cannot have void parameters"),
                });
            } else if self.types[*parameter] == Type::VaList && !external_c {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("signature {owner} cannot take va_list storage by value"),
                });
            } else if matches!(self.types[*parameter], Type::Atomic(_)) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("signature {owner} cannot take atomic storage by value"),
                });
            } else if matches!(self.types[*parameter], Type::Opaque(_)) {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!(
                        "signature {owner} parameter requires a complete type (only pointers may \
                         reference an opaque struct)"
                    ),
                });
            }
        }
        if signature.result >= self.types.len() {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!(
                    "signature {owner} references missing result type {}",
                    signature.result
                ),
            });
        } else if self.types[signature.result] == Type::VaList {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!("signature {owner} cannot return va_list storage by value"),
            });
        } else if matches!(self.types[signature.result], Type::Atomic(_)) {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!("signature {owner} cannot return atomic storage by value"),
            });
        } else if matches!(self.types[signature.result], Type::Opaque(_)) {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!(
                    "signature {owner} result requires a complete type (only pointers may \
                     reference an opaque struct)"
                ),
            });
        }
    }

    fn verify_function_aggregate_signatures(&self, errors: &mut Vec<VerifyError>) {
        for (function_id, function) in self.functions.iter().enumerate() {
            for id in function
                .signature
                .params
                .iter()
                .chain(std::iter::once(&function.signature.result))
            {
                if let Some(message) =
                    self.by_value_aggregate_error(&format!("function {function_id} signature"), *id)
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: None,
                        message,
                    });
                }
            }
        }
    }

    fn verify_origins(&self, errors: &mut Vec<VerifyError>) {
        let mut check = |origin: Option<&SourceOrigin>, where_: String| {
            if let Some(origin) = origin {
                if origin.file.trim().is_empty() || origin.line == 0 || origin.column == 0 {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("{where_} has invalid source origin"),
                    });
                }
            }
        };
        for (value, entry) in self.values.iter().enumerate() {
            check(entry.origin.as_ref(), format!("value {value}"));
        }
        for (global, entry) in self.globals.iter().enumerate() {
            check(entry.origin.as_ref(), format!("global {global}"));
        }
        for (function, entry) in self.functions.iter().enumerate() {
            check(entry.origin.as_ref(), format!("function {function}"));
            for (block, entry) in entry.blocks.iter().enumerate() {
                check(entry.origin.as_ref(), format!("block {block}"));
                check(
                    entry.terminator_origin.as_ref(),
                    format!("terminator in block {block}"),
                );
                for (instruction, op) in entry.instructions.iter().enumerate() {
                    let origin = instruction_origin(op);
                    check(
                        origin,
                        format!("instruction {instruction} in block {block}"),
                    );
                }
            }
        }
    }

    /// True when the module uses any `tuir 0.2` C1 construct and therefore
    /// needs an explicit target before it can be lowered.
    pub fn uses_c1(&self) -> bool {
        self.types
            .iter()
            .any(|ty| ty.is_c_integer() || ty.is_float())
            || self.functions.iter().flat_map(|f| &f.blocks).any(|block| {
                block.instructions.iter().any(|instruction| {
                    matches!(
                        instruction,
                        Instruction::IntConst { .. }
                            | Instruction::FloatConst { .. }
                            | Instruction::CheckedInt { .. }
                            | Instruction::IntBin { .. }
                            | Instruction::IntUn { .. }
                            | Instruction::IntCmp { .. }
                            | Instruction::FloatBin { .. }
                            | Instruction::FloatNeg { .. }
                            | Instruction::FloatCmp { .. }
                            | Instruction::FpConvert { .. }
                            | Instruction::IntToFloat { .. }
                            | Instruction::FloatToInt { .. }
                            | Instruction::FloatToBool { .. }
                            | Instruction::SizeOf { .. }
                            | Instruction::AlignOf { .. }
                    )
                })
            })
    }

    pub fn verify(&self) -> Result<(), Vec<VerifyError>> {
        if let Some(id) = self.cyclic_storage_type() {
            return Err(vec![VerifyError {
                function: None,
                block: None,
                message: format!("type {id} has a by-value storage cycle"),
            }]);
        }
        let mut errors = Vec::new();
        self.verify_types(&mut errors);
        self.verify_function_aggregate_signatures(&mut errors);
        self.verify_origins(&mut errors);
        for (kind, entries) in [
            ("constructor", &self.constructors),
            ("destructor", &self.destructors),
        ] {
            let mut seen = std::collections::HashSet::new();
            for &(id, _) in entries {
                let message = if !seen.insert(id) {
                    format!("duplicate {kind} registration")
                } else if let Some(function) = self.functions.get(id) {
                    if function.external.is_some()
                        || function.blocks.is_empty()
                        || function.linkage == Linkage::Weak
                        || function.name == "main"
                        || !function.signature.params.is_empty()
                        || function.signature.variadic
                        || self.types.get(function.signature.result) != Some(&Type::Void)
                    {
                        format!("{kind} must be a non-weak void function definition with no parameters, other than main")
                    } else {
                        continue;
                    }
                } else {
                    format!("unknown {kind} function")
                };
                errors.push(VerifyError {
                    function: Some(id),
                    block: None,
                    message,
                });
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let mut definitions = vec![0usize; self.values.len()];
        for function in &self.functions {
            for &parameter in &function.params {
                if let Some(count) = definitions.get_mut(parameter) {
                    *count += 1;
                }
            }
            for block in &function.blocks {
                for &parameter in &block.params {
                    if let Some(count) = definitions.get_mut(parameter) {
                        *count += 1;
                    }
                }
                for instruction in &block.instructions {
                    for result in instruction_results(instruction) {
                        if let Some(count) = definitions.get_mut(result) {
                            *count += 1;
                        }
                    }
                }
            }
        }
        for (value, count) in definitions.into_iter().enumerate() {
            if count != 1 {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value} must have exactly one definition, got {count}"),
                });
            }
        }
        let mut link_names = std::collections::HashSet::new();
        for (function_id, function) in self.functions.iter().enumerate() {
            let link_name = function
                .external
                .as_ref()
                .map_or(function.name.as_str(), |symbol| symbol.link_name.as_str());
            if !link_names.insert(link_name) {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "duplicate function link name".into(),
                });
            }
            if function.linkage == Linkage::Internal && function.external.is_some() {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "internal function must not carry external symbol info".into(),
                });
            }
            if let Some(symbol) = &function.external {
                // `c` is a plain C function symbol; `method` is a Tuzo method
                // implementation exported from another module. Method symbols
                // carry the by-value `SEL` (a struct) argument that plain C
                // declarations never spell, so the two domains admit different
                // parameter shapes.
                let c_domain = symbol.domain == "c";
                let method_domain = symbol.domain == "method";
                let memset_intrinsic = c_domain && symbol.link_name == "llvm.memset.p0.i64";
                let supported = |ty: &Type| {
                    matches!(
                        ty,
                        Type::I32 | Type::Pointer(_) | Type::Block(_) | Type::Function(_)
                    ) || (memset_intrinsic && matches!(ty, Type::I8 | Type::Bool))
                        || (c_domain
                            && (ty.is_c_integer()
                                || matches!(
                                    ty,
                                    Type::Bool
                                        | Type::Nullptr
                                        | Type::CFloat
                                        | Type::CDouble
                                        | Type::CLongDouble
                                        | Type::Complex(_)
                                        | Type::Struct { .. }
                                        | Type::VaList
                                )))
                        || (method_domain
                            && (ty.is_c_integer()
                                || matches!(
                                    ty,
                                    Type::I8
                                        | Type::Bool
                                        | Type::Struct { .. }
                                        | Type::CFloat
                                        | Type::CDouble
                                        | Type::CLongDouble
                                )))
                };
                let result_supported = match self.types[function.signature.result] {
                    Type::I32 | Type::Void | Type::Pointer(_) => true,
                    Type::Function(_) => c_domain,
                    Type::I8 => method_domain,
                    Type::Bool => c_domain || method_domain,
                    ref ty if method_domain => {
                        // The backend shares aggregate return lowering, as in Clang Targets/AArch64.cpp AArch64ABIInfo::classifyReturnType.
                        ty.is_c_integer()
                            || matches!(
                                ty,
                                Type::Struct { .. }
                                    | Type::CFloat
                                    | Type::CDouble
                                    | Type::CLongDouble
                            )
                    }
                    ref ty if c_domain => {
                        ty.is_c_integer()
                            || matches!(
                                ty,
                                Type::Nullptr
                                    | Type::CFloat
                                    | Type::CDouble
                                    | Type::CLongDouble
                                    | Type::Complex(_)
                                    | Type::Struct { .. }
                            )
                    }
                    _ => false,
                };
                if !(c_domain || method_domain)
                    || symbol.calling_convention != "c"
                    || symbol.link_name.is_empty()
                    || !function.params.is_empty()
                    || !function.blocks.is_empty()
                    || function
                        .signature
                        .params
                        .iter()
                        .any(|ty| !supported(&self.types[*ty]))
                    || !result_supported
                {
                    errors.push(VerifyError { function: Some(function_id), block: None, message: "unsupported external C declaration (requires i32/pointer/block parameters, i32/void/pointer result and no body)".into() });
                }
                continue;
            }
            if function.signature.params.len() != function.params.len() {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "parameter count does not match function type".into(),
                });
            }
            for (index, &value_id) in function.params.iter().enumerate() {
                match self.values.get(value_id) {
                    Some(value)
                        if function.signature.params.get(index) == Some(&value.ty)
                            && matches!(value.kind, ValueKind::Parameter {
                                function, index: parameter_index, ..
                            } if function == function_id && parameter_index == index) =>
                    {
                        if matches!(value.kind, ValueKind::Parameter { noalias: true, .. })
                            && !matches!(self.types.get(value.ty), Some(Type::Pointer(_)))
                        {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: None,
                                message: format!(
                                    "noalias parameter {index} must have pointer type"
                                ),
                            });
                        }
                    }
                    Some(_) => errors.push(VerifyError {
                        function: Some(function_id),
                        block: None,
                        message: format!("parameter {index} has invalid value metadata"),
                    }),
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: None,
                        message: format!("parameter {index} references missing value {value_id}"),
                    }),
                }
            }
            self.verify_value_uses(function_id, function, &mut errors);
            for (block_id, block) in function.blocks.iter().enumerate() {
                if block_id == 0 && !block.params.is_empty() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "entry block cannot have parameters".into(),
                    });
                }
                for (index, &id) in block.params.iter().enumerate() {
                    let valid = self.values.get(id).is_some_and(|value| {
                        self.types.get(value.ty).is_some()
                            && value.kind
                                == (ValueKind::BlockParameter {
                                    function: function_id,
                                    block: block_id,
                                    index,
                                })
                    });
                    if !valid {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("block parameter {index} has invalid value metadata or type (value {id})"),
                        });
                    }
                }
                if block.terminator.is_none() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block has no terminator".into(),
                    });
                }
                for (instruction_index, instruction) in block.instructions.iter().enumerate() {
                    self.verify_instruction(
                        function_id,
                        block_id,
                        instruction_index,
                        instruction,
                        &mut errors,
                    );
                }
                if let Some(term) = &block.terminator {
                    self.verify_terminator(function_id, block_id, function, term, &mut errors);
                }
            }
            self.verify_atomic_ownership(function_id, function, &mut errors);
            self.verify_local_arc(function_id, function, &mut errors);
            self.verify_dynamic_stack(function_id, function, &mut errors);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Elide same-block null ARC pairs for the standard Tuzo runtime.
    pub fn elide_null_arc_pairs(&mut self) -> Result<usize, Vec<VerifyError>> {
        self.verify()?;
        let mut removed = 0;
        for function in &mut self.functions {
            for block in &mut function.blocks {
                let null_values: std::collections::HashSet<_> = block
                    .instructions
                    .iter()
                    .filter_map(|instruction| match instruction {
                        Instruction::NullPointer { result, .. } => Some(*result),
                        _ => None,
                    })
                    .collect();
                let mut pending = None;
                let mut removable = std::collections::HashSet::new();
                for (index, instruction) in block.instructions.iter().enumerate() {
                    match instruction {
                        Instruction::ArcLocal {
                            op: ArcLocalOp::Acquire,
                            value: Operand::Value(value),
                            ..
                        } if null_values.contains(value) => pending = Some((*value, index)),
                        Instruction::ArcLocal {
                            op: ArcLocalOp::Release,
                            value: Operand::Value(value),
                            ..
                        } => {
                            if let Some((acquired, acquire)) = pending.take() {
                                if acquired == *value {
                                    removable.insert(acquire);
                                    removable.insert(index);
                                }
                            }
                        }
                        Instruction::NullPointer { .. }
                        | Instruction::IntConst { .. }
                        | Instruction::Add { .. }
                        | Instruction::Sub { .. }
                        | Instruction::Mul { .. } => {}
                        _ => pending = None,
                    }
                }
                if removable.is_empty() {
                    continue;
                }
                let instructions = std::mem::take(&mut block.instructions);
                block.instructions = instructions
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, instruction)| {
                        (!removable.contains(&index)).then_some(instruction)
                    })
                    .collect();
                removed += removable.len() / 2;
                for (new_index, instruction) in block.instructions.iter().enumerate() {
                    for result in instruction_results(instruction) {
                        if let ValueKind::Instruction { index, .. } = &mut self.values[result].kind
                        {
                            *index = new_index;
                        }
                    }
                }
            }
        }
        self.verify()?;
        Ok(removed)
    }

    /// Elide redundant retain/store/release on verified, non-escaping strong slots.
    pub fn elide_arc_slot_self_assignments(&mut self) -> Result<usize, Vec<VerifyError>> {
        self.verify()?;
        let mut removed = 0;
        for function in &mut self.functions {
            for block in &mut function.blocks {
                let mut matching_load = None;
                let before = block.instructions.len();
                block.instructions.retain(|instruction| {
                    let previous = matching_load;
                    match instruction {
                        Instruction::Load {
                            result,
                            address: Operand::Value(slot),
                            volatile: false,
                            ..
                        } => {
                            matching_load = Some((*result, *slot));
                        }
                        Instruction::IntConst { .. }
                        | Instruction::CheckedInt { .. }
                        | Instruction::IntBin { .. }
                        | Instruction::IntUn { .. }
                        | Instruction::IntCmp { .. }
                        | Instruction::IntConvert { .. }
                        | Instruction::Add { .. }
                        | Instruction::Sub { .. }
                        | Instruction::Mul { .. } => {}
                        Instruction::ArcSlot {
                            address: Operand::Value(slot),
                            op: ArcSlotOp::ReplaceBorrowed(Operand::Value(value)),
                            ..
                        } if previous == Some((*value, *slot)) => {
                            matching_load = None;
                            return false;
                        }
                        _ => matching_load = None,
                    }
                    true
                });
                if before != block.instructions.len() {
                    removed += before - block.instructions.len();
                    for (index, instruction) in block.instructions.iter().enumerate() {
                        for result in instruction_results(instruction) {
                            if let ValueKind::Instruction { index: old, .. } =
                                &mut self.values[result].kind
                            {
                                *old = index;
                            }
                        }
                    }
                }
            }
        }
        self.verify()?;
        Ok(removed)
    }

    fn verify_dynamic_stack(
        &self,
        id: FunctionId,
        function: &Function,
        errors: &mut Vec<VerifyError>,
    ) {
        if !function
            .blocks
            .iter()
            .flat_map(|block| &block.instructions)
            .any(|inst| {
                matches!(
                    inst,
                    Instruction::StackSave { .. }
                        | Instruction::StackRestore { .. }
                        | Instruction::ArrayAlloca { .. }
                )
            })
        {
            return;
        }
        let mut incoming = vec![None; function.blocks.len()];
        incoming[0] = Some(Vec::new());
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            let mut live = incoming[index].clone().unwrap();
            let block = &function.blocks[index];
            let mut report = |message: &str| {
                errors.push(VerifyError {
                    function: Some(id),
                    block: Some(index),
                    message: message.into(),
                })
            };
            for inst in &block.instructions {
                match inst {
                    Instruction::StackSave { result, .. } => live.push(*result),
                    Instruction::StackRestore {
                        token: Operand::Value(token),
                        ..
                    } => {
                        if live.pop() != Some(*token) {
                            report("stack.restore must match the most recent live stack.save");
                        }
                    }
                    Instruction::ArrayAlloca { .. } if live.is_empty() => {
                        report("alloca.array requires a live stack.save");
                    }
                    _ => {}
                }
            }
            let mut propagate = |target: BlockId| {
                let Some(state) = incoming.get_mut(target) else {
                    return;
                };
                match state {
                    Some(expected) if *expected != live => {
                        report("inconsistent dynamic stack state at CFG join")
                    }
                    None => {
                        *state = Some(live.clone());
                        pending.push(target);
                    }
                    _ => {}
                }
            };
            match &block.terminator {
                Some(Terminator::AsmGoto {
                    fallthrough,
                    targets,
                    ..
                }) => {
                    for target in std::iter::once(fallthrough).chain(targets) {
                        propagate(*target);
                    }
                }
                Some(Terminator::Jump { target, .. }) => propagate(*target),
                Some(Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                }) => {
                    propagate(*then_block);
                    propagate(*else_block);
                }
                Some(Terminator::Return(_)) if !live.is_empty() => {
                    report("dynamic stack state remains live at return")
                }
                _ => {}
            }
        }
    }

    fn verify_local_arc(&self, id: FunctionId, function: &Function, errors: &mut Vec<VerifyError>) {
        use std::collections::BTreeSet;
        if !function
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|inst| {
                matches!(
                    inst,
                    Instruction::ArcLocal { .. }
                        | Instruction::ArcSlot { .. }
                        | Instruction::ArcField { .. }
                )
            })
        {
            return;
        }
        let slots: BTreeSet<_> = function
            .blocks
            .iter()
            .flat_map(|body| &body.instructions)
            .filter_map(|inst| match inst {
                Instruction::ArcSlot {
                    address: Operand::Value(slot),
                    ..
                } => Some(*slot),
                _ => None,
            })
            .collect();
        let fields: BTreeSet<_> = function
            .blocks
            .iter()
            .flat_map(|body| &body.instructions)
            .filter_map(|inst| match inst {
                Instruction::ArcField {
                    address: Operand::Value(field),
                    ..
                } => Some(*field),
                _ => None,
            })
            .collect();
        let mut acquired = BTreeSet::new();
        for (block, body) in function.blocks.iter().enumerate() {
            let mut check_address_use = |operand: &Operand, inst: Option<&Instruction>| {
                let Operand::Value(value) = operand else {
                    return;
                };
                let message = if slots.contains(value) {
                    if matches!(inst, Some(Instruction::ArcSlot { address, .. } | Instruction::Load { address, .. }) if std::ptr::eq(address, operand))
                    {
                        return;
                    }
                    "ARC slot address may only be used by slot operations or a direct load"
                } else if fields.contains(value) {
                    if matches!(inst, Some(Instruction::ArcField { address, .. } | Instruction::Load { address, .. }) if std::ptr::eq(address, operand))
                    {
                        return;
                    }
                    "ARC field address may only be used by field operations or a direct load"
                } else {
                    return;
                };
                errors.push(VerifyError {
                    function: Some(id),
                    block: Some(block),
                    message: message.into(),
                });
            };
            for inst in &body.instructions {
                for operand in instruction_operands(inst) {
                    check_address_use(operand, Some(inst));
                }
            }
            match &body.terminator {
                Some(Terminator::Return(Some(value))) => check_address_use(value, None),
                Some(Terminator::Jump { args, .. }) => {
                    args.iter().for_each(|arg| check_address_use(arg, None));
                }
                Some(Terminator::Branch {
                    condition,
                    then_args,
                    else_args,
                    ..
                }) => {
                    check_address_use(condition, None);
                    then_args
                        .iter()
                        .chain(else_args)
                        .for_each(|arg| check_address_use(arg, None));
                }
                _ => {}
            }
            for inst in &body.instructions {
                if let Instruction::ArcLocal {
                    op: ArcLocalOp::Acquire,
                    value: Operand::Value(value),
                    ..
                } = inst
                {
                    if !acquired.insert(*value) || !self.values.get(*value).is_some_and(|v| {
                        matches!(v.kind, ValueKind::Instruction { function, block: producer, .. } if function == id && producer == block)
                            || matches!(v.kind, ValueKind::BlockParameter { function, block: producer, .. } if function == id && producer == block)
                    }) {
                        errors.push(VerifyError { function: Some(id), block: Some(block), message: "ARC acquisition must be unique and in the value's defining block".into() });
                    }
                }
            }
        }
        let mut incoming = vec![None; function.blocks.len()];
        incoming[0] = Some(BTreeSet::new());
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            let mut live = incoming[index].clone().unwrap();
            let mut report = |message: &str| {
                errors.push(VerifyError {
                    function: Some(id),
                    block: Some(index),
                    message: message.into(),
                })
            };
            let block = &function.blocks[index];
            for inst in &block.instructions {
                if let Instruction::ArcLocal {
                    op,
                    value: Operand::Value(value),
                    ..
                } = inst
                {
                    match op {
                        ArcLocalOp::Acquire if !live.insert(*value) => {
                            report("ARC resource acquired twice")
                        }
                        ArcLocalOp::Acquire => {}
                        _ if !live.remove(value) => report("ARC settlement requires a live +1"),
                        _ => {}
                    }
                }
                if let Instruction::ArcField {
                    op: ArcFieldOp::ReplaceOwned(value),
                    ..
                } = inst
                {
                    match value {
                        Operand::Value(value) if live.remove(value) => {}
                        _ => report("owning ARC field replacement requires a live +1"),
                    }
                }
                if let Instruction::ArcSlot {
                    address: Operand::Value(slot),
                    op,
                    ..
                } = inst
                {
                    match op {
                        ArcSlotOp::Init(value) | ArcSlotOp::ReplaceOwned(value) => {
                            if !matches!(value, Operand::Value(id) if !slots.contains(id) && live.remove(id))
                            {
                                report("owning ARC slot operation requires a live +1");
                            }
                            if matches!(op, ArcSlotOp::Init(_)) {
                                if !live.insert(*slot) {
                                    report("ARC slot initialized twice");
                                }
                            } else if !live.contains(slot) {
                                report("ARC slot replacement requires an initialized slot");
                            }
                        }
                        ArcSlotOp::ReplaceBorrowed(_) => {
                            if !live.contains(slot) {
                                report("ARC slot replacement requires an initialized slot");
                            }
                        }
                        ArcSlotOp::Drop | ArcSlotOp::Transfer => {
                            if !live.remove(slot) {
                                report("ARC slot settlement requires an initialized slot");
                            }
                        }
                    }
                }
                if let Instruction::Load {
                    address: Operand::Value(slot),
                    ..
                } = inst
                {
                    if slots.contains(slot) && !live.contains(slot) {
                        report("ARC slot read requires an initialized slot");
                    }
                }
            }
            let mut propagate = |target: BlockId| {
                if target >= incoming.len() {
                    return;
                }
                match &incoming[target] {
                    Some(state) if *state != live => {
                        report("inconsistent ARC resources at CFG join")
                    }
                    _ => {}
                }
                if incoming[target].is_none() {
                    incoming[target] = Some(live.clone());
                    pending.push(target);
                }
            };
            match &block.terminator {
                Some(Terminator::AsmGoto {
                    fallthrough,
                    targets,
                    ..
                }) => {
                    for target in std::iter::once(fallthrough).chain(targets) {
                        propagate(*target);
                    }
                }
                Some(Terminator::Jump { target, .. }) => propagate(*target),
                Some(Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                }) => {
                    propagate(*then_block);
                    propagate(*else_block);
                }
                Some(Terminator::Return(_)) if !live.is_empty() => {
                    report("ARC resources remain live at return")
                }
                _ => {}
            }
        }
    }

    /// True when `id` directly addresses typed atomic storage (C5c).
    fn atomic_address_origin(&self, id: ValueId) -> bool {
        let Some(value) = self.values.get(id) else {
            return false;
        };
        let ValueKind::Instruction {
            function,
            block,
            index,
        } = value.kind
        else {
            return false;
        };
        let Some(instruction) = self
            .functions
            .get(function)
            .and_then(|function| function.blocks.get(block))
            .and_then(|block| block.instructions.get(index))
        else {
            return false;
        };
        match instruction {
            Instruction::Alloca { element, .. } => {
                matches!(self.types.get(*element), Some(Type::Atomic(_)))
            }
            Instruction::GlobalAddress { global, .. } => matches!(
                self.globals.get(*global).map(|global| &global.data),
                Some(GlobalData::Symbol(symbol))
                    if matches!(self.types.get(symbol.ty), Some(Type::Atomic(_)))
            ),
            Instruction::FieldAddress { result, .. } => *result == id,
            _ => false,
        }
    }

    /// C5c: a typed atomic storage address may appear only as the address of
    /// an atomic instruction. Copying it into a parameter,
    /// block argument, call, store or cast would let plain accesses alias the
    /// object, so every other use is rejected.
    fn verify_atomic_ownership(
        &self,
        function_id: FunctionId,
        function: &Function,
        errors: &mut Vec<VerifyError>,
    ) {
        let is_atomic_pointer = |id: ValueId| {
            self.values.get(id).is_some_and(|value| {
                matches!(
                    self.types.get(value.ty),
                    Some(Type::Pointer(inner))
                        if matches!(self.types.get(*inner), Some(Type::Atomic(_)))
                )
            })
        };
        let report = |block_id: BlockId, errors: &mut Vec<VerifyError>| {
            errors.push(VerifyError {
                function: Some(function_id),
                block: Some(block_id),
                message: "an atomic object address may only come from an alloca or an atomic \
                          global and only feed the address of an atomic instruction (C5c)"
                    .into(),
            });
        };
        for parameter in &function.params {
            if is_atomic_pointer(*parameter) {
                report(0, errors);
            }
        }
        for (block_id, block) in function.blocks.iter().enumerate() {
            for parameter in &block.params {
                if is_atomic_pointer(*parameter) {
                    report(block_id, errors);
                }
            }
            for instruction in &block.instructions {
                let address = match instruction {
                    Instruction::AtomicInit { address, .. }
                    | Instruction::AtomicLoad { address, .. }
                    | Instruction::AtomicStore { address, .. }
                    | Instruction::AtomicRmw { address, .. }
                    | Instruction::AtomicCmpXchg { address, .. } => Some(address),
                    _ => None,
                };
                for operand in instruction_operands(instruction) {
                    let Operand::Value(id) = operand else {
                        continue;
                    };
                    if !is_atomic_pointer(*id) {
                        continue;
                    }
                    let allowed = address.is_some_and(
                        |address| matches!(address, Operand::Value(address) if address == id),
                    );
                    if !allowed || !self.atomic_address_origin(*id) {
                        report(block_id, errors);
                    }
                }
            }
            let terminator_operands: Vec<&Operand> = match &block.terminator {
                Some(Terminator::Return(Some(value))) => vec![value],
                Some(Terminator::Branch {
                    condition,
                    then_args,
                    else_args,
                    ..
                }) => std::iter::once(condition)
                    .chain(then_args)
                    .chain(else_args)
                    .collect(),
                Some(Terminator::Jump { args, .. } | Terminator::AsmGoto { args, .. }) => {
                    args.iter().collect()
                }
                _ => Vec::new(),
            };
            for operand in terminator_operands {
                if let Operand::Value(id) = operand {
                    if is_atomic_pointer(*id) {
                        report(block_id, errors);
                    }
                }
            }
        }
    }

    fn verify_value_uses(
        &self,
        function_id: FunctionId,
        function: &Function,
        errors: &mut Vec<VerifyError>,
    ) {
        let count = function.blocks.len();
        if count == 0 {
            errors.push(VerifyError {
                function: Some(function_id),
                block: None,
                message: "function has no entry block".into(),
            });
            return;
        }
        let mut predecessors = vec![Vec::new(); count];
        for (block_id, block) in function.blocks.iter().enumerate() {
            let targets = match &block.terminator {
                Some(Terminator::Jump { target, .. }) => vec![*target],
                Some(Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                }) => vec![*then_block, *else_block],
                Some(Terminator::AsmGoto {
                    fallthrough,
                    targets,
                    ..
                }) => std::iter::once(*fallthrough)
                    .chain(targets.iter().copied())
                    .collect(),
                Some(Terminator::Unreachable) => Vec::new(),
                _ => Vec::new(),
            };
            for target in targets {
                if target < count {
                    predecessors[target].push(block_id);
                }
            }
        }
        let mut reachable = vec![false; count];
        reachable[0] = true;
        loop {
            let mut changed = false;
            for block in 1..count {
                if !reachable[block] && predecessors[block].iter().any(|&p| reachable[p]) {
                    reachable[block] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut dominators = vec![reachable.clone(); count];
        for block in 0..count {
            if block == 0 || !reachable[block] {
                dominators[block].fill(false);
                dominators[block][block] = true;
            }
        }
        loop {
            let mut changed = false;
            for block in 1..count {
                if !reachable[block] {
                    continue;
                }
                let mut next = reachable.clone();
                for &predecessor in &predecessors[block] {
                    if reachable[predecessor] {
                        for (candidate, present) in next.iter_mut().enumerate() {
                            *present &= dominators[predecessor][candidate];
                        }
                    }
                }
                next[block] = true;
                if next != dominators[block] {
                    dominators[block] = next;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (block_id, block) in function.blocks.iter().enumerate() {
            let check = |operand: &Operand, use_index: usize, errors: &mut Vec<VerifyError>| {
                let Operand::Value(id) = operand else {
                    return;
                };
                let valid = self.values.get(*id).is_some_and(|value| match value.kind {
                    ValueKind::Parameter {
                        function, index, ..
                    } => {
                        function == function_id
                            && self.functions[function_id].params.get(index) == Some(id)
                    }
                    ValueKind::BlockParameter {
                        function: owner,
                        block: definition_block,
                        index,
                    } => {
                        owner == function_id
                            && function
                                .blocks
                                .get(definition_block)
                                .and_then(|block| block.params.get(index))
                                == Some(id)
                            && (definition_block == block_id
                                || (reachable[block_id]
                                    && dominators[block_id].get(definition_block) == Some(&true)))
                    }
                    ValueKind::Instruction {
                        function: owner,
                        block: definition_block,
                        index,
                    } => {
                        owner == function_id
                            && function
                                .blocks
                                .get(definition_block)
                                .and_then(|block| block.instructions.get(index))
                                .is_some_and(|instruction| {
                                    instruction_results(instruction).contains(id)
                                })
                            && if definition_block == block_id {
                                index < use_index
                            } else {
                                // A use in an unreachable block never executes:
                                // dominance is vacuous there (as in LLVM), which
                                // keeps dead switch arms and labels inside dead
                                // code representable (C4a).
                                !reachable[block_id]
                                    || dominators[block_id].get(definition_block) == Some(&true)
                            }
                    }
                });
                if !valid {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!(
                            "value {id} has no dominating definition in this function"
                        ),
                    });
                }
            };
            for (index, instruction) in block.instructions.iter().enumerate() {
                for operand in instruction_operands(instruction) {
                    check(operand, index, errors);
                }
                for value in instruction_value_operands(instruction) {
                    check(&Operand::Value(*value), index, errors);
                }
            }
            match &block.terminator {
                Some(Terminator::Return(Some(value))) => {
                    check(value, block.instructions.len(), errors)
                }
                Some(Terminator::Branch {
                    condition,
                    then_args,
                    else_args,
                    ..
                }) => {
                    check(condition, block.instructions.len(), errors);
                    for operand in then_args.iter().chain(else_args) {
                        check(operand, block.instructions.len(), errors);
                    }
                }
                Some(Terminator::Jump { args, .. } | Terminator::AsmGoto { args, .. }) => {
                    for operand in args {
                        check(operand, block.instructions.len(), errors);
                    }
                }
                _ => {}
            }
        }
    }

    fn verify_instruction(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        instruction_index: usize,
        instruction: &Instruction,
        errors: &mut Vec<VerifyError>,
    ) {
        let check_operand = |operand: &Operand, expected: TypeId, errors: &mut Vec<VerifyError>| {
            let actual = self.operand_type(operand);
            if actual != Some(expected) {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: format!(
                        "operand type mismatch: expected {}, got {:?}",
                        self.type_name(expected),
                        actual.map(|id| self.type_name(id))
                    ),
                });
            }
        };
        match instruction {
            Instruction::Add {
                result, lhs, rhs, ..
            }
            | Instruction::Sub {
                result, lhs, rhs, ..
            }
            | Instruction::Mul {
                result, lhs, rhs, ..
            } => {
                check_operand(lhs, self.i32_type(), errors);
                check_operand(rhs, self.i32_type(), errors);
                self.check_result(function_id, block_id, *result, self.i32_type(), errors);
            }
            Instruction::CompareEq {
                result, lhs, rhs, ..
            } => {
                let lhs_ty = self.operand_type(lhs);
                let rhs_ty = self.operand_type(rhs);
                let comparable = match lhs_ty.and_then(|id| self.types.get(id)) {
                    Some(Type::I32 | Type::Bool) => lhs_ty == rhs_ty,
                    Some(Type::Function(_)) => lhs_ty == rhs_ty,
                    Some(Type::Pointer(_)) => {
                        lhs_ty == rhs_ty
                            && matches!(
                                rhs_ty.and_then(|id| self.types.get(id)),
                                Some(Type::Pointer(_))
                            )
                    }
                    _ => false,
                };
                if !comparable {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "cmp.eq requires matching i32, bool, pointer or function operands"
                            .into(),
                    });
                }
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::CompareLt {
                result, lhs, rhs, ..
            } => {
                let lhs_ty = self.operand_type(lhs);
                let rhs_ty = self.operand_type(rhs);
                let comparable = match (
                    lhs_ty.and_then(|id| self.types.get(id)),
                    rhs_ty.and_then(|id| self.types.get(id)),
                ) {
                    (Some(Type::I32), Some(Type::I32)) => true,
                    (Some(Type::Pointer(_)), Some(Type::Pointer(_))) => lhs_ty == rhs_ty,
                    _ => false,
                };
                if !comparable {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "cmp.slt requires matching i32 or pointer operands".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::IntConvert {
                result,
                value,
                target,
                ..
            } => {
                let scalar = |ty: Option<TypeId>| {
                    ty.and_then(|id| self.types.get(id))
                        .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                };
                if !scalar(self.operand_type(value)) || !scalar(Some(*target)) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "int.convert requires integer/bool source and target".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::IntConst {
                result, ty, value, ..
            } => {
                match self.types.get(*ty) {
                    Some(target) if target.is_integer() => {}
                    _ => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "int.const requires an integer type".into(),
                    }),
                }
                match parse_decimal_integer(value) {
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("int.const value `{value}` is not a decimal integer"),
                    }),
                    Some(value)
                        if value < 0
                            && self
                                .types
                                .get(*ty)
                                .is_some_and(Type::is_unsigned_integer_kind) =>
                    {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "int.const cannot be negative for an unsigned type".into(),
                        });
                    }
                    Some(_) => {}
                }
                self.check_result(function_id, block_id, *result, *ty, errors);
            }
            Instruction::FloatConst {
                result, ty, value, ..
            } => {
                if !self.types.get(*ty).is_some_and(Type::is_float) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "float.const requires a floating type".into(),
                    });
                }
                if !is_float_const_spelling(self.types.get(*ty), value) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("invalid float.const spelling `{value}`"),
                    });
                }
                self.check_result(function_id, block_id, *result, *ty, errors);
            }
            Instruction::CheckedInt {
                result,
                op,
                address,
                lhs,
                rhs,
                ..
            } => {
                let destination = match self.operand_type(address).and_then(|id| self.types.get(id))
                {
                    Some(Type::Pointer(element)) => self.types.get(*element),
                    _ => None,
                };
                if !matches!(op, IntBinOp::Add | IntBinOp::Sub | IntBinOp::Mul)
                    || !destination.is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                    || ![lhs, rhs].into_iter().all(|operand| {
                        self.operand_type(operand)
                            .and_then(|id| self.types.get(id))
                            .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool)
                    })
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "checked arithmetic requires add, sub or mul, two integers, and an integer destination pointer".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::IntBin {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => {
                let lhs_ty = self.operand_type_in(lhs, *ty);
                let rhs_ty = self.operand_type_in(rhs, *ty);
                let selected = match (*ty, lhs_ty, rhs_ty) {
                    (Some(annotated), Some(lhs), Some(rhs)) => {
                        if lhs != rhs || annotated != lhs {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: format!(
                                    "{} operands must share the annotated integer type",
                                    op.opcode()
                                ),
                            });
                        }
                        Some(annotated)
                    }
                    (None, Some(lhs), Some(rhs)) => {
                        if lhs != rhs {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: format!(
                                    "{} operands must have the same integer type",
                                    op.opcode()
                                ),
                            });
                        }
                        Some(lhs)
                    }
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("{} operands are invalid", op.opcode()),
                        });
                        None
                    }
                };
                if let Some(selected) = selected {
                    let ty = self.types.get(selected);
                    if !ty.is_some_and(Type::is_integer) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("{} requires integer operands", op.opcode()),
                        });
                    }
                    let signedness_ok = match op {
                        IntBinOp::Sdiv | IntBinOp::Srem | IntBinOp::Ashr => {
                            ty.and_then(Type::signed_integer) == Some(true)
                        }
                        IntBinOp::Udiv | IntBinOp::Urem | IntBinOp::Lshr => {
                            ty.and_then(Type::signed_integer) == Some(false)
                        }
                        _ => true,
                    };
                    if !signedness_ok {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!(
                                "{} requires an integer type with known matching signedness",
                                op.opcode()
                            ),
                        });
                    }
                    self.check_result(function_id, block_id, *result, selected, errors);
                }
            }
            Instruction::IntUn {
                result,
                op,
                value,
                ty,
                ..
            } => {
                let Some(selected) = self.operand_type_in(value, *ty) else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("{} operand is invalid", op.opcode()),
                    });
                    return;
                };
                if ty.is_some_and(|annotated| annotated != selected) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("{} annotation does not match its operand", op.opcode()),
                    });
                }
                if !self.types.get(selected).is_some_and(Type::is_integer) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("{} requires an integer operand", op.opcode()),
                    });
                }
                self.check_result(function_id, block_id, *result, selected, errors);
            }
            Instruction::IntCmp {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => {
                let lhs_ty = self.operand_type_in(lhs, *ty);
                let rhs_ty = self.operand_type_in(rhs, *ty);
                let selected = match (*ty, lhs_ty, rhs_ty) {
                    (Some(annotated), Some(lhs), Some(rhs)) => {
                        if lhs != rhs || annotated != lhs {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: format!(
                                    "{} operands must share the annotated type",
                                    op.opcode()
                                ),
                            });
                        }
                        Some(annotated)
                    }
                    (None, Some(lhs), Some(rhs)) => {
                        if lhs != rhs {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: format!(
                                    "{} operands must have the same type",
                                    op.opcode()
                                ),
                            });
                        }
                        Some(lhs)
                    }
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("{} operands are invalid", op.opcode()),
                        });
                        None
                    }
                };
                if let Some(selected) = selected {
                    let ty = self.types.get(selected);
                    let allowed = if op.is_signed_order() || op.is_unsigned_order() {
                        ty.is_some_and(Type::is_integer)
                    } else {
                        ty.is_some_and(|ty| {
                            ty.is_integer()
                                || *ty == Type::Bool
                                || matches!(ty, Type::Pointer(_) | Type::Function(_))
                        })
                    };
                    if !allowed {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!("{} does not accept this operand type", op.opcode()),
                        });
                    }
                    if op.is_signed_order() && ty.and_then(Type::signed_integer) != Some(true) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!(
                                "{} requires a signed integer type with known signedness",
                                op.opcode()
                            ),
                        });
                    }
                    if op.is_unsigned_order() && ty.and_then(Type::signed_integer) != Some(false) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!(
                                "{} requires an unsigned integer type with known signedness",
                                op.opcode()
                            ),
                        });
                    }
                }
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::FloatBin {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => {
                self.verify_float_pair(
                    function_id,
                    block_id,
                    op.opcode(),
                    lhs,
                    rhs,
                    *ty,
                    Some(*result),
                    errors,
                );
            }
            Instruction::FloatNeg {
                result, value, ty, ..
            } => {
                let selected = self.operand_type(value);
                if ty.is_some_and(|annotated| Some(annotated) != selected) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fneg annotation does not match its operand".into(),
                    });
                }
                let valid = selected
                    .and_then(|id| self.types.get(id))
                    .is_some_and(Type::is_float);
                if !valid {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fneg requires a floating operand".into(),
                    });
                }
                if let Some(selected) = selected {
                    self.check_result(function_id, block_id, *result, selected, errors);
                }
            }
            Instruction::FloatCmp {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => {
                self.verify_float_pair(
                    function_id,
                    block_id,
                    op.opcode(),
                    lhs,
                    rhs,
                    *ty,
                    None,
                    errors,
                );
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::FpConvert {
                result,
                value,
                target,
                ..
            } => {
                let source_float = self
                    .operand_type(value)
                    .and_then(|id| self.types.get(id))
                    .is_some_and(Type::is_float);
                if !source_float || !self.types.get(*target).is_some_and(Type::is_float) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fp.convert requires floating source and target".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::IntToFloat {
                result,
                value,
                target,
                ..
            } => {
                let source_integer = self
                    .operand_type(value)
                    .and_then(|id| self.types.get(id))
                    .is_some_and(|ty| ty.is_integer() || *ty == Type::Bool);
                if !source_integer || !self.types.get(*target).is_some_and(Type::is_float) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "int.to_fp requires an integer/bool source and floating target"
                            .into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::FloatToInt {
                result,
                value,
                target,
                ..
            } => {
                let source_float = self
                    .operand_type(value)
                    .and_then(|id| self.types.get(id))
                    .is_some_and(Type::is_float);
                if !source_float || !self.types.get(*target).is_some_and(Type::is_integer) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fp.to_int requires floating source and integer target".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::FloatToBool { result, value, .. } => {
                let source_float = self
                    .operand_type(value)
                    .and_then(|id| self.types.get(id))
                    .is_some_and(Type::is_float);
                if !source_float {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fp.to_bool requires a floating operand".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
            Instruction::SizeOf {
                result,
                source,
                target,
                ..
            }
            | Instruction::AlignOf {
                result,
                source,
                target,
                ..
            } => {
                let mut base = *source;
                let sized = loop {
                    match self.types.get(base) {
                        Some(Type::Array { element, length }) if *length > 0 && *element < base => {
                            base = *element;
                        }
                        Some(ty) => {
                            break ty.is_integer()
                                || ty.is_float()
                                || (base != *source && matches!(ty, Type::Function(_)))
                                || matches!(
                                    ty,
                                    Type::Bool
                                        | Type::Nullptr
                                        | Type::Pointer(_)
                                        | Type::Struct { .. }
                                        | Type::Atomic(_)
                                        | Type::Complex(_)
                                )
                        }
                        None => break false,
                    }
                };
                if !sized {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "size.of/align.of accept only complete scalar, pointer, or aggregate types (C3d)".into(),
                    });
                }
                if self.types.get(*target) != Some(&Type::CULong) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "size.of/align.of result must be the target size_t type (c_ulong for Darwin LP64)".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::StackSave { result, .. } => {
                let token = self.values.get(*result).map(|value| value.ty);
                if !matches!(token.and_then(|ty| self.types.get(ty)), Some(Type::Pointer(pointee)) if self.types.get(*pointee) == Some(&Type::Void))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "stack.save result must be ptr<void>".into(),
                    });
                }
            }
            Instruction::StackRestore { token, .. } => {
                let saved = match token {
                    Operand::Value(id) => self.values.get(*id).is_some_and(|value| match value.kind {
                        ValueKind::Instruction { function, block, index } => matches!(
                            self.functions.get(function).and_then(|f| f.blocks.get(block)).and_then(|b| b.instructions.get(index)),
                            Some(Instruction::StackSave { result, .. }) if result == id
                        ),
                        _ => false,
                    }),
                    _ => false,
                };
                if !saved {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "stack.restore requires a stack.save result".into(),
                    });
                }
            }
            Instruction::Alloca {
                result,
                element,
                align,
                ..
            }
            | Instruction::ArrayAlloca {
                result,
                element,
                align,
                ..
            } => {
                if align.is_some_and(|align| !align.is_power_of_two() || align > (1 << 32)) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "alloca alignment must be a power of two up to 2^32".into(),
                    });
                }
                if let Instruction::ArrayAlloca { count, .. } = instruction {
                    if self.operand_type(count).and_then(|ty| self.types.get(ty))
                        != Some(&Type::CULong)
                    {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "alloca.array count must be c_ulong".into(),
                        });
                    }
                    if matches!(
                        self.types.get(*element),
                        Some(Type::Atomic(_) | Type::VaList | Type::Function(_) | Type::Block(_))
                    ) || type_size_align(self, *element, DataModel::host())
                        .is_none_or(|(size, _)| size == 0)
                    {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "alloca.array element type is unsupported".into(),
                        });
                    }
                }
                if *element >= self.types.len() || self.types.get(*element) == Some(&Type::Void) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "alloca element type is invalid".into(),
                    });
                } else if matches!(self.types.get(*element), Some(Type::Opaque(_))) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "alloca requires a complete element type".into(),
                    });
                }
                let pointer = self
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(*element));
                if pointer.is_none() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "alloca requires an interned pointer type".into(),
                    });
                } else {
                    self.check_result(function_id, block_id, *result, pointer.unwrap(), errors);
                }
            }
            Instruction::Load {
                result, address, ..
            } => {
                let Some(pointer) = self.operand_type(address).and_then(|id| self.types.get(id))
                else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "load address must be a pointer".into(),
                    });
                    return;
                };
                let Type::Pointer(element) = pointer else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "load address must be a pointer".into(),
                    });
                    return;
                };
                if self.types.get(*element) == Some(&Type::Void) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "load from a void pointer is invalid".into(),
                    });
                    return;
                }
                if matches!(self.types.get(*element), Some(Type::Array { .. })) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "loading an array value is invalid; use array.decay".into(),
                    });
                    return;
                }
                if matches!(self.types.get(*element), Some(Type::Atomic(_))) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "loading an atomic object requires atomic.load (C5c)".into(),
                    });
                    return;
                }
                self.check_result(function_id, block_id, *result, *element, errors);
            }
            Instruction::ArcField { address, op, .. } => {
                let element = self
                    .operand_type(address)
                    .and_then(|ty| match self.types.get(ty) {
                        Some(Type::Pointer(element)) => Some(*element),
                        _ => None,
                    });
                let valid = element.is_some_and(|ty| self.is_arc_pointer_type(ty))
                    && matches!(address, Operand::Value(id) if self.values.get(*id).is_some_and(|v| {
                        matches!(v.kind, ValueKind::Instruction { function, block, index } if function == function_id
                            && matches!(self.functions.get(function).and_then(|f| f.blocks.get(block)).and_then(|b| b.instructions.get(index)), Some(Instruction::FieldAddress { result, .. }) if result == id))
                    }));
                if !valid {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ARC field requires an object-pointer field address".into(),
                    });
                } else if let ArcFieldOp::ReplaceOwned(value) | ArcFieldOp::ReplaceBorrowed(value) =
                    op
                {
                    check_operand(value, element.unwrap(), errors);
                }
            }
            Instruction::ArcSlot { address, op, .. } => {
                let element = self
                    .operand_type(address)
                    .and_then(|ty| match self.types.get(ty) {
                        Some(Type::Pointer(element)) => Some(*element),
                        _ => None,
                    });
                let valid = element.is_some_and(|ty| self.is_arc_pointer_type(ty))
                    && matches!(address, Operand::Value(id) if self.values.get(*id).is_some_and(|v| {
                        matches!(v.kind, ValueKind::Instruction { function, block, index } if function == function_id
                            && matches!(self.functions.get(function).and_then(|f| f.blocks.get(block)).and_then(|b| b.instructions.get(index)), Some(Instruction::Alloca { result, .. }) if result == id))
                    }));
                if !valid {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ARC slot requires a local object-pointer alloca".into(),
                    });
                } else if let Some(value) = op.value() {
                    check_operand(value, element.unwrap(), errors);
                }
            }
            Instruction::ArcLocal { value, .. } => {
                if !matches!(value, Operand::Value(_))
                    || !self.operand_type(value).is_some_and(|ty| self.is_arc_pointer_type(ty))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ARC requires an SSA object pointer".into(),
                    });
                }
            }
            Instruction::Store { address, value, .. } => {
                let Some(pointer) = self.operand_type(address).and_then(|id| self.types.get(id))
                else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "store address must be a pointer".into(),
                    });
                    return;
                };
                if let Type::Pointer(element) = pointer {
                    if self.types.get(*element) == Some(&Type::Void) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "store through a void pointer is invalid".into(),
                        });
                        return;
                    }
                    if matches!(self.types.get(*element), Some(Type::Array { .. })) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "storing an array value is invalid; arrays are not assignable"
                                .into(),
                        });
                        return;
                    }
                    if matches!(self.types.get(*element), Some(Type::Atomic(_))) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "storing an atomic object requires atomic.store or \
                                      atomic.init (C5c)"
                                .into(),
                        });
                        return;
                    }
                    check_operand(value, *element, errors);
                } else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "store address must be a pointer".into(),
                    });
                }
            }
            Instruction::BitfieldLoad {
                result,
                address,
                ty,
                bit_offset,
                bit_width,
                ..
            } => {
                if !self.check_bitfield_access(
                    function_id,
                    block_id,
                    address,
                    *ty,
                    *bit_offset,
                    *bit_width,
                    errors,
                ) {
                    return;
                }
                self.check_result(function_id, block_id, *result, *ty, errors);
            }
            Instruction::BitfieldStore {
                address,
                value,
                ty,
                bit_offset,
                bit_width,
                ..
            } => {
                if !self.check_bitfield_access(
                    function_id,
                    block_id,
                    address,
                    *ty,
                    *bit_offset,
                    *bit_width,
                    errors,
                ) {
                    return;
                }
                check_operand(value, *ty, errors);
            }
            Instruction::GlobalAddress { result, global, .. } => {
                if *global >= self.globals.len() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("global.address references missing global {global}"),
                    });
                }
                let bytes = self.types.iter().position(|ty| *ty == Type::I8);
                let c_char = self.types.iter().position(|ty| *ty == Type::CChar);
                let pointer = match self.globals.get(*global) {
                    Some(Global {
                        data: GlobalData::CfString { ty: element, .. },
                        ..
                    }) => self
                        .types
                        .iter()
                        .position(|ty| *ty == Type::Pointer(*element)),
                    Some(Global {
                        data: GlobalData::Symbol(symbol),
                        ..
                    }) => self
                        .types
                        .iter()
                        .position(|ty| *ty == Type::Pointer(symbol.ty)),
                    Some(Global {
                        data: GlobalData::Extern(symbol),
                        ..
                    }) => self
                        .types
                        .iter()
                        .position(|ty| *ty == Type::Pointer(symbol.ty)),
                    _ => c_char.into_iter().chain(bytes).find_map(|element| {
                        self.types
                            .iter()
                            .position(|ty| *ty == Type::Pointer(element))
                    }),
                };
                match pointer {
                    Some(pointer) => {
                        self.check_result(function_id, block_id, *result, pointer, errors)
                    }
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "global.address requires an interned pointer type of the global"
                            .into(),
                    }),
                }
            }
            Instruction::FieldAddress {
                result,
                base,
                field,
                ..
            } => {
                let field_ty = match self
                    .operand_type(base)
                    .and_then(|id| self.types.get(id))
                    .and_then(|pointer| match pointer {
                        Type::Pointer(element) => self.types.get(*element),
                        _ => None,
                    })
                    .and_then(|struct_type| match struct_type {
                        Type::Struct { fields, .. } => fields.get(*field).map(|field| field.ty),
                        Type::Complex(element) if *field < 2 => Some(*element),
                        _ => None,
                    }) {
                    Some(field_ty) => field_ty,
                    None => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message:
                                "field.address requires a pointer to a struct with an in-range field"
                                    .into(),
                        });
                        return;
                    }
                };
                let pointer = self
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(field_ty));
                match pointer {
                    Some(pointer) => {
                        self.check_result(function_id, block_id, *result, pointer, errors)
                    }
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "field.address requires an interned pointer type".into(),
                    }),
                }
            }
            Instruction::ArrayDecay {
                result, address, ..
            } => {
                let element = match self
                    .operand_type(address)
                    .and_then(|id| self.types.get(id))
                    .and_then(|pointer| match pointer {
                        Type::Pointer(inner) => self.types.get(*inner),
                        _ => None,
                    }) {
                    Some(Type::Array { element, .. }) => *element,
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "array.decay requires a pointer to an array".into(),
                        });
                        return;
                    }
                };
                let pointer = self
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(element));
                match pointer {
                    Some(pointer) => {
                        self.check_result(function_id, block_id, *result, pointer, errors)
                    }
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "array.decay requires an interned element pointer type".into(),
                    }),
                }
            }
            Instruction::NullPointer {
                result, pointer, ..
            } => {
                if !matches!(
                    self.types.get(*pointer),
                    Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_) | Type::Nullptr)
                ) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "null.ptr requires a pointer, function, block or nullptr_t type"
                            .into(),
                    });
                    return;
                }
                self.check_result(function_id, block_id, *result, *pointer, errors);
            }
            Instruction::PtrIntCast {
                result,
                value,
                target,
                ..
            } => {
                let source = self.operand_type(value).and_then(|id| self.types.get(id));
                let destination = self.types.get(*target);
                let is_integer = |ty: Option<&Type>| ty.is_some_and(Type::is_integer);
                let is_pointer = |ty: Option<&Type>| matches!(ty, Some(Type::Pointer(_)));
                if !(is_integer(source) && is_pointer(destination)
                    || (is_pointer(source) || matches!(source, Some(Type::Function(_))))
                        && is_integer(destination))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ptr.int.cast requires a pointer and an integer, or an integer and a data pointer".into(),
                    });
                    return;
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::PtrCast {
                result,
                value,
                target,
                ..
            } => {
                let castable = |ty: Option<&Type>| {
                    matches!(
                        ty,
                        Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
                    )
                };
                let target_is_castable = castable(self.types.get(*target));
                let source_is_castable = self
                    .operand_type(value)
                    .and_then(|id| self.types.get(id))
                    .is_some_and(|ty| {
                        matches!(ty, Type::Pointer(_) | Type::Function(_) | Type::Block(_))
                    });
                if !source_is_castable || !target_is_castable {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ptr.cast requires pointer, function or block operands".into(),
                    });
                    return;
                }
                let touches_atomic = |ty: Option<&Type>| matches!(ty, Some(Type::Pointer(inner)) if matches!(self.types.get(*inner), Some(Type::Atomic(_))));
                if touches_atomic(self.types.get(*target))
                    || touches_atomic(self.operand_type(value).and_then(|id| self.types.get(id)))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ptr.cast cannot cast an atomic object address away (C5c)".into(),
                    });
                    return;
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::PtrOffset {
                result,
                base,
                index,
                ..
            } => {
                let base_ty = self.operand_type(base);
                let element = match base_ty.and_then(|id| self.types.get(id)) {
                    Some(Type::Pointer(element)) => *element,
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "ptr.offset base must be a pointer".into(),
                        });
                        return;
                    }
                };
                if self.types.get(element) == Some(&Type::Void) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ptr.offset cannot scale a void pointer".into(),
                    });
                    return;
                }
                if !self
                    .operand_type(index)
                    .and_then(|ty| self.types.get(ty))
                    .is_some_and(|ty| matches!(ty, Type::I32 | Type::CULong))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "ptr.offset index operand type mismatch: expected i32 or c_ulong"
                            .into(),
                    });
                }
                self.check_result(function_id, block_id, *result, base_ty.unwrap(), errors);
            }
            Instruction::CallBlock {
                result,
                callee,
                args,
                ..
            } => {
                let signature = match self.operand_type(callee).and_then(|ty| self.types.get(ty)) {
                    Some(Type::Block(signature)) => signature,
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "block call callee must have Block type".into(),
                        });
                        return;
                    }
                };
                if signature.result >= self.types.len()
                    || signature.params.iter().any(|ty| *ty >= self.types.len())
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block call signature references missing type".into(),
                    });
                }
                if signature.variadic {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "variadic block calls are outside the tuir 0.3 slice".into(),
                    });
                    return;
                }
                if args.len() != signature.params.len() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "block call argument count does not match signature".into(),
                    });
                }
                for (arg, expected) in args.iter().zip(&signature.params) {
                    check_operand(arg, *expected, errors);
                }
                if signature.result == self.void_type() {
                    if result.is_some() {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "void block call must not have a result".into(),
                        });
                    }
                } else if let Some(result) = result {
                    self.check_result(function_id, block_id, *result, signature.result, errors);
                } else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "non-void block call must have a result".into(),
                    });
                }
            }
            Instruction::InlineAsm { result, args, .. } => {
                let register_type = |id| {
                    self.types
                        .get(id)
                        .is_some_and(|ty: &Type| ty.is_integer() || matches!(ty, Type::Pointer(_)))
                };
                if result.is_some_and(|id| {
                    !self
                        .values
                        .get(id)
                        .is_some_and(|value| register_type(value.ty))
                }) || args
                    .iter()
                    .any(|arg| !self.operand_type(arg).is_some_and(register_type))
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "inline assembly requires integer or pointer register operands"
                            .into(),
                    });
                }
            }
            Instruction::VaStart { list, .. } | Instruction::VaEnd { list, .. } => {
                self.verify_va_list_value(function_id, block_id, *list, errors);
                if matches!(instruction, Instruction::VaStart { .. })
                    && !self.functions[function_id].signature.variadic
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "va.start requires a variadic function definition".into(),
                    });
                }
            }
            Instruction::VaCopy { dst, src, .. } => {
                self.verify_va_list_value(function_id, block_id, *dst, errors);
                self.verify_va_list_value(function_id, block_id, *src, errors);
            }
            Instruction::VaArg { result, list, .. } => {
                self.verify_va_list_value(function_id, block_id, *list, errors);
                let ty = self.values.get(*result).map(|value| value.ty);
                let supported = ty.and_then(|ty| self.types.get(ty)).is_some_and(|ty| {
                    ty.is_integer()
                        || ty.is_float()
                        || matches!(
                            ty,
                            Type::Bool
                                | Type::Nullptr
                                | Type::Pointer(_)
                                | Type::Struct { .. }
                                | Type::Complex(_)
                        )
                });
                if !supported {
                    errors.push(VerifyError { function: Some(function_id), block: Some(block_id), message: "va.arg supports scalar integer, floating, nullptr_t, pointer and aggregate types only".into() });
                }
            }
            Instruction::FnAddress {
                result,
                function: callee,
                ..
            } => {
                let Some(target) = self.functions.get(*callee) else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("fn.address references missing function {callee}"),
                    });
                    return;
                };
                let expected = self
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Function(target.signature.clone()));
                match expected {
                    Some(expected) => {
                        self.check_result(function_id, block_id, *result, expected, errors)
                    }
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fn.address requires the callee signature type".into(),
                    }),
                }
            }
            Instruction::CallIndirect {
                result,
                callee,
                args,
                ..
            } => {
                let signature = match self.operand_type(callee).and_then(|ty| self.types.get(ty)) {
                    Some(Type::Function(signature)) => signature,
                    _ => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "indirect call callee must have Function type".into(),
                        });
                        return;
                    }
                };
                if signature.result >= self.types.len()
                    || signature.params.iter().any(|ty| *ty >= self.types.len())
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "indirect call signature references missing type".into(),
                    });
                }
                let fixed = signature.params.len();
                if args.len() < fixed || (!signature.variadic && args.len() != fixed) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "indirect call argument count does not match signature".into(),
                    });
                }
                for (arg, expected) in args.iter().zip(&signature.params) {
                    check_operand(arg, *expected, errors);
                }
                self.verify_varargs(function_id, block_id, args, fixed, errors);
                if signature.result == self.void_type() {
                    if result.is_some() {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "void indirect call must not have a result".into(),
                        });
                    }
                } else if let Some(result) = result {
                    self.check_result(function_id, block_id, *result, signature.result, errors);
                } else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "non-void indirect call must have a result".into(),
                    });
                }
            }
            Instruction::Call {
                result,
                function: callee,
                args,
                ..
            } => {
                let Some(target) = self.functions.get(*callee) else {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("call references missing function {callee}"),
                    });
                    return;
                };
                let signature = &target.signature;
                let fixed = signature.params.len();
                let count_ok = if signature.variadic {
                    args.len() >= fixed
                } else {
                    args.len() == fixed
                };
                if !count_ok {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "call argument count does not match callee".into(),
                    });
                }
                for (arg, expected) in args.iter().zip(&signature.params) {
                    check_operand(arg, *expected, errors);
                }
                self.verify_varargs(function_id, block_id, args, fixed, errors);
                if let Some(result) = result {
                    self.check_result(
                        function_id,
                        block_id,
                        *result,
                        target.signature.result,
                        errors,
                    );
                }
            }
            Instruction::AtomicFence { order, .. } => {
                if *order == AtomicOrder::Relaxed {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "invalid atomic fence order".into(),
                    });
                }
            }
            Instruction::AtomicInit { address, value, .. } => {
                let Some(element) = self.atomic_pointer_element(address) else {
                    self.push_atomic_address_error(function_id, block_id, errors);
                    return;
                };
                check_operand(value, element, errors);
            }
            Instruction::AtomicLoad {
                result,
                address,
                order,
                ..
            } => {
                if matches!(order, AtomicOrder::Release | AtomicOrder::AcqRel) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "invalid atomic load ordering".into(),
                    });
                }
                let Some(element) = self.scalar_atomic_pointer_element(address) else {
                    self.push_atomic_address_error(function_id, block_id, errors);
                    return;
                };
                self.check_result(function_id, block_id, *result, element, errors);
            }
            Instruction::AtomicStore {
                address,
                value,
                order,
                ..
            } => {
                if matches!(order, AtomicOrder::Acquire | AtomicOrder::AcqRel) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "invalid atomic store ordering".into(),
                    });
                }
                let Some(element) = self.scalar_atomic_pointer_element(address) else {
                    self.push_atomic_address_error(function_id, block_id, errors);
                    return;
                };
                check_operand(value, element, errors);
            }
            Instruction::AtomicRmw {
                result,
                op,
                address,
                value,
                ..
            } => {
                let Some(element) = self.scalar_atomic_pointer_element(address) else {
                    self.push_atomic_address_error(function_id, block_id, errors);
                    return;
                };
                match (self.types.get(element), op) {
                    (Some(Type::Pointer(pointee)), AtomicRmwOp::Add | AtomicRmwOp::Sub) => {
                        if matches!(
                            self.types.get(*pointee),
                            Some(Type::Function(_) | Type::Block(_) | Type::Atomic(_))
                        ) || !type_size_align(self, *pointee, DataModel::AARCH64)
                            .is_some_and(|(size, _)| size != 0)
                        {
                            errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: "atomic pointer add/sub requires a complete nonzero-sized object pointee (C5c)".into(),
                            });
                        }
                        match self.clong_type() {
                            Some(clong) => check_operand(value, clong, errors),
                            None => errors.push(VerifyError {
                                function: Some(function_id),
                                block: Some(block_id),
                                message: "atomic.rmw on a pointer requires the c_long step type"
                                    .into(),
                            }),
                        }
                    }
                    (
                        Some(Type::Pointer(_)),
                        AtomicRmwOp::And | AtomicRmwOp::Or | AtomicRmwOp::Xor,
                    ) => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "atomic.rmw on a pointer supports add/sub/xchg only (C5c)"
                                .into(),
                        });
                    }
                    (Some(Type::Bool), AtomicRmwOp::Add | AtomicRmwOp::Sub) => {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "atomic.rmw on bool supports and/or/xor/xchg only".into(),
                        })
                    }
                    _ => check_operand(value, element, errors),
                }
                self.check_result(function_id, block_id, *result, element, errors);
            }
            Instruction::AtomicCmpXchg {
                result,
                address,
                expected,
                desired,
                failure_order,
                ..
            } => {
                if matches!(failure_order, AtomicOrder::Release | AtomicOrder::AcqRel) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "atomic.cmpxchg failure order cannot be release or acq_rel".into(),
                    });
                }
                let Some(element) = self.atomic_pointer_element(address) else {
                    self.push_atomic_address_error(function_id, block_id, errors);
                    return;
                };
                match self
                    .types
                    .iter()
                    .position(|ty| *ty == Type::Pointer(element))
                {
                    Some(expected_pointer) => check_operand(expected, expected_pointer, errors),
                    None => errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message:
                            "atomic.cmpxchg requires the interned `ptr<T>` expected-value type"
                                .into(),
                    }),
                }
                check_operand(desired, element, errors);
                self.check_result(function_id, block_id, *result, self.bool_type(), errors);
            }
        }
        for value_id in instruction_results(instruction) {
            if let Some(value) = self.values.get(value_id) {
                if value.kind
                    != (ValueKind::Instruction {
                        function: function_id,
                        block: block_id,
                        index: instruction_index,
                    })
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!(
                            "result value {value_id} has invalid instruction metadata"
                        ),
                    });
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_float_pair(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        opcode: &str,
        lhs: &Operand,
        rhs: &Operand,
        annotation: Option<TypeId>,
        result: Option<ValueId>,
        errors: &mut Vec<VerifyError>,
    ) {
        let lhs_ty = self.operand_type(lhs);
        let rhs_ty = self.operand_type(rhs);
        let selected = match (annotation, lhs_ty, rhs_ty) {
            (Some(annotated), Some(lhs), Some(rhs)) => {
                if lhs != rhs || annotated != lhs {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("{opcode} operands must share the annotated type"),
                    });
                }
                Some(annotated)
            }
            (None, Some(lhs), Some(rhs)) => {
                if lhs != rhs {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("{opcode} operands must have the same type"),
                    });
                }
                Some(lhs)
            }
            _ => {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: format!("{opcode} operands are invalid"),
                });
                None
            }
        };
        if let Some(selected) = selected {
            if !self.types.get(selected).is_some_and(Type::is_float) {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: format!("{opcode} requires floating operands"),
                });
            }
            if let Some(result) = result {
                self.check_result(function_id, block_id, result, selected, errors);
            }
        }
    }

    fn verify_terminator(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        function: &Function,
        term: &Terminator,
        errors: &mut Vec<VerifyError>,
    ) {
        match term {
            Terminator::Return(value) => match value {
                Some(value) => {
                    if self.operand_type(value) != Some(function.signature.result) {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: "return type does not match function result".into(),
                        });
                    }
                }
                None if function.signature.result != self.void_type() => errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: "non-void function must return a value".into(),
                }),
                None => {}
            },
            Terminator::Branch {
                condition,
                then_block,
                then_args,
                else_block,
                else_args,
            } => {
                if self.operand_type(condition) != Some(self.bool_type()) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "branch condition must be bool".into(),
                    });
                }
                for (target, args) in [(then_block, then_args), (else_block, else_args)] {
                    self.verify_edge(
                        function_id,
                        block_id,
                        function,
                        *target,
                        args,
                        "branch",
                        errors,
                    );
                }
            }
            Terminator::AsmGoto {
                args,
                fallthrough,
                targets,
                ..
            } => {
                let mut destinations = std::collections::HashSet::from([*fallthrough]);
                if targets.is_empty()
                    || targets.iter().any(|target| !destinations.insert(*target))
                    || args.iter().any(|arg| {
                        !self
                            .operand_type(arg)
                            .and_then(|ty| self.types.get(ty))
                            .is_some_and(|ty| ty.is_integer() || matches!(ty, Type::Pointer(_)))
                    })
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "asm goto requires distinct destinations and integer or pointer operands".into(),
                    });
                }
                for target in destinations {
                    self.verify_edge(
                        function_id,
                        block_id,
                        function,
                        target,
                        &[],
                        "asm goto",
                        errors,
                    );
                }
            }
            Terminator::Unreachable => {}
            Terminator::Jump { target, args } => {
                self.verify_edge(
                    function_id,
                    block_id,
                    function,
                    *target,
                    args,
                    "jump",
                    errors,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_edge(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        function: &Function,
        target: BlockId,
        args: &[Operand],
        kind: &str,
        errors: &mut Vec<VerifyError>,
    ) {
        let mut report = |message| {
            errors.push(VerifyError {
                function: Some(function_id),
                block: Some(block_id),
                message,
            })
        };
        let Some(block) = function.blocks.get(target) else {
            report(format!("{kind} references missing block {target}"));
            return;
        };
        if args.len() != block.params.len() {
            report(format!(
                "edge to block {target} argument count mismatch: expected {}, got {}",
                block.params.len(),
                args.len()
            ));
        }
        for (index, (arg, param)) in args.iter().zip(&block.params).enumerate() {
            let expected = self.values.get(*param).map(|value| value.ty);
            if expected.is_none() || self.operand_type(arg) != expected {
                report(format!(
                    "edge to block {target} argument {index} type mismatch"
                ));
            }
        }
    }

    fn verify_va_list_value(
        &self,
        function: FunctionId,
        block: BlockId,
        value: ValueId,
        errors: &mut Vec<VerifyError>,
    ) {
        let valid = self.values.get(value).is_some_and(|value| {
            matches!(self.types.get(value.ty), Some(Type::Pointer(inner)) if self.types.get(*inner) == Some(&Type::VaList))
        });
        if !valid {
            errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: "va_list instruction requires a value pointing to va_list storage".into(),
            });
        }
    }

    fn check_result(
        &self,
        function: FunctionId,
        block: BlockId,
        value: ValueId,
        expected: TypeId,
        errors: &mut Vec<VerifyError>,
    ) {
        match self.values.get(value) {
            Some(v) if v.ty == expected => {}
            Some(v) => errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!(
                    "result value {value} has type {}, expected {}",
                    self.type_name(v.ty),
                    self.type_name(expected)
                ),
            }),
            None => errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!("instruction references missing result value {value}"),
            }),
        }
    }

    fn check_bitfield_access(
        &self,
        function: FunctionId,
        block: BlockId,
        address: &Operand,
        ty: TypeId,
        bit_offset: u32,
        bit_width: u32,
        errors: &mut Vec<VerifyError>,
    ) -> bool {
        let declared = self.types.get(ty);
        let bits = match declared {
            Some(Type::Bool) => Some(1),
            Some(other) if other.is_integer() => integer_bits(other),
            _ => None,
        };
        let Some(bits) = bits else {
            errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: "bit-field access requires an integer declared type".into(),
            });
            return false;
        };
        if bit_width == 0 || bit_width > bits {
            errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!(
                    "bit-field width {bit_width} does not fit its {bits}-bit declared type"
                ),
            });
            return false;
        }
        // `address` points at the byte holding the first bit; `bit_offset` is
        // its index inside that byte (spec §8.20 layout convention).
        if bit_offset >= 8 {
            errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: format!("bit-field offset {bit_offset} is outside its byte storage unit"),
            });
            return false;
        }
        let pointee = self
            .operand_type(address)
            .and_then(|id| match self.types.get(id) {
                Some(Type::Pointer(inner)) => Some(*inner),
                _ => None,
            });
        if pointee != Some(ty) {
            errors.push(VerifyError {
                function: Some(function),
                block: Some(block),
                message: "bit-field address must point at the declared type".into(),
            });
            return false;
        }
        true
    }

    pub fn operand_type(&self, operand: &Operand) -> Option<TypeId> {
        match operand {
            Operand::Value(id) => self.values.get(*id).map(|v| v.ty),
            Operand::I32(_) => Some(self.i32_type()),
            Operand::Bool(_) => Some(self.bool_type()),
        }
    }

    /// Literal operands carry no identity of their own; inside an annotated C1
    /// instruction they adopt the annotation, which is the only context the
    /// verifier may use for them.
    pub fn operand_type_in(&self, operand: &Operand, annotation: Option<TypeId>) -> Option<TypeId> {
        match (operand, annotation) {
            (Operand::I32(_), Some(annotated))
                if self.types.get(annotated).is_some_and(Type::is_integer) =>
            {
                Some(annotated)
            }
            (Operand::Bool(_), Some(annotated))
                if self.types.get(annotated) == Some(&Type::Bool) =>
            {
                Some(annotated)
            }
            _ => self.operand_type(operand),
        }
    }
    fn type_name(&self, id: TypeId) -> String {
        match self.types.get(id) {
            Some(
                ty @ (Type::Void
                | Type::I32
                | Type::I64
                | Type::I8
                | Type::Bool
                | Type::CChar
                | Type::CSChar
                | Type::CUChar
                | Type::CShort
                | Type::CUShort
                | Type::CInt
                | Type::CUInt
                | Type::CLong
                | Type::CULong
                | Type::CLongLong
                | Type::CULongLong
                | Type::CFloat
                | Type::CDouble
                | Type::CLongDouble
                | Type::Nullptr),
            ) => ty.text_name().into(),
            Some(Type::BitInt { bits, unsigned }) => {
                let prefix = if *unsigned { "unsigned " } else { "" };
                format!("{prefix}_BitInt({bits})")
            }
            Some(Type::Pointer(inner)) => format!("{}*", self.type_name(*inner)),
            Some(Type::Block(signature)) => {
                let params = signature
                    .params
                    .iter()
                    .map(|param| self.type_name(*param))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("block ({params}) -> {}", self.type_name(signature.result))
            }
            Some(Type::Function(signature)) => {
                let params = signature
                    .params
                    .iter()
                    .map(|param| self.type_name(*param))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("fn ({params}) -> {}", self.type_name(signature.result))
            }
            Some(Type::Struct { name, .. }) => format!("struct \"{name}\""),
            Some(Type::Complex(element)) => format!("complex<{}>", self.type_name(*element)),
            Some(Type::Array { element, length }) => {
                format!("{}[{length}]", self.type_name(*element))
            }
            Some(Type::VaList) => "va_list".into(),
            Some(Type::Atomic(inner)) => format!("_Atomic {}", self.type_name(*inner)),
            Some(Type::Opaque(name)) => format!("opaque \"{name}\""),
            None => format!("type#{id}"),
        }
    }
    fn void_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::Void)
            .unwrap_or(usize::MAX)
    }
    fn i32_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::I32)
            .unwrap_or(usize::MAX)
    }
    fn bool_type(&self) -> TypeId {
        self.types
            .iter()
            .position(|t| *t == Type::Bool)
            .unwrap_or(usize::MAX)
    }
    fn clong_type(&self) -> Option<TypeId> {
        self.types.iter().position(|t| *t == Type::CLong)
    }

    /// The contained type of a supported `_Atomic T` (C5c): `_Bool`, a C
    /// character/integer type, or an object pointer.
    pub fn atomic_element(&self, ty: TypeId) -> Option<TypeId> {
        match self.types.get(ty) {
            Some(Type::Atomic(inner)) if self.atomic_element_supported(*inner) => Some(*inner),
            _ => None,
        }
    }

    pub fn atomic_element_supported(&self, ty: TypeId) -> bool {
        match self.types.get(ty) {
            Some(Type::Pointer(pointee)) => self.types.get(*pointee).is_some_and(|ty| {
                !matches!(ty, Type::Function(_) | Type::Block(_) | Type::Atomic(_))
            }),
            Some(ty) => *ty == Type::Bool || ty.is_c_integer(),
            None => false,
        }
    }

    /// Element of `ptr<atomic<T>>`, the only address shape an atomic
    /// instruction accepts.
    fn atomic_pointer_element(&self, address: &Operand) -> Option<TypeId> {
        match self.operand_type(address).and_then(|id| self.types.get(id)) {
            Some(Type::Pointer(inner)) => self.atomic_element(*inner),
            _ => None,
        }
    }

    pub fn scalar_atomic_pointer_element(&self, address: &Operand) -> Option<TypeId> {
        let Type::Pointer(inner) = self.types.get(self.operand_type(address)?)? else {
            return None;
        };
        self.atomic_element(*inner)
            .or_else(|| self.atomic_element_supported(*inner).then_some(*inner))
    }

    fn push_atomic_address_error(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        errors: &mut Vec<VerifyError>,
    ) {
        errors.push(VerifyError {
            function: Some(function_id),
            block: Some(block_id),
            message: "atomic instructions require a `ptr<atomic<T>>` address with a \
                      `_Bool`, C integer, or object pointer element (C5c)"
                .into(),
        });
    }

    /// C default argument promotions (C17 6.5.2.2p6) are performed by the
    /// builder; the verifier only accepts extra variadic operands that are
    /// already in their promoted form.
    fn verify_varargs(
        &self,
        function_id: FunctionId,
        block_id: BlockId,
        args: &[Operand],
        fixed: usize,
        errors: &mut Vec<VerifyError>,
    ) {
        for (index, arg) in args.iter().enumerate().skip(fixed) {
            if !self
                .operand_type(arg)
                .is_some_and(|ty| self.is_default_promoted(ty))
            {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: Some(block_id),
                    message: format!(
                        "variadic argument {index} is not in its default-promoted form"
                    ),
                });
            }
        }
    }

    fn is_default_promoted(&self, ty: TypeId) -> bool {
        matches!(
            self.types.get(ty),
            Some(
                Type::CInt
                    | Type::CUInt
                    | Type::CLong
                    | Type::CULong
                    | Type::CLongLong
                    | Type::CULongLong
                    | Type::BitInt { .. }
                    // Clang SemaExpr.cpp, DefaultArgumentPromotion: C23 keeps nullptr_t.
                    | Type::Nullptr
                    | Type::CDouble
                    | Type::CLongDouble
                    | Type::Pointer(_)
                    | Type::Function(_)
                    // Aggregates take no default-argument promotion; the
                    // Darwin arm64 anonymous-argument ABI is applied by the
                    // backend, which also rejects unsupported shapes.
                    | Type::Struct { .. }
                    | Type::Complex(_)
            )
        )
    }

    pub fn dump(&self) -> String {
        let mut out = String::new();
        writeln!(out, "module {}", self.name).unwrap();
        for (id, global) in self.globals.iter().enumerate() {
            match &global.data {
                GlobalData::Bytes(bytes) => {
                    let bytes = bytes
                        .iter()
                        .map(|byte| byte.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(out, "data @g{id} [{bytes}]").unwrap();
                }
                GlobalData::CfString { text, .. } => {
                    writeln!(out, "cfstring @g{id} {text:?}").unwrap();
                }
                GlobalData::Symbol(symbol) => {
                    writeln!(
                        out,
                        "global @g{id} {} {} ({} items)",
                        symbol.name,
                        self.type_name(symbol.ty),
                        symbol.init.len()
                    )
                    .unwrap();
                }
                GlobalData::Extern(symbol) => {
                    writeln!(
                        out,
                        "extern @g{id} {} {}",
                        symbol.name,
                        self.type_name(symbol.ty)
                    )
                    .unwrap();
                }
            }
        }
        for (id, function) in self.functions.iter().enumerate() {
            write!(out, "fn @{}#{} (", function.name, id).unwrap();
            for (index, ty) in function.signature.params.iter().enumerate() {
                if index != 0 {
                    out.push_str(", ");
                }
                write!(out, "{} %arg{}", self.type_name(*ty), index).unwrap();
            }
            writeln!(out, ") -> {} {{", self.type_name(function.signature.result)).unwrap();
            for (block_id, block) in function.blocks.iter().enumerate() {
                write!(out, "  bb{} ({})", block_id, block.name).unwrap();
                if !block.params.is_empty() {
                    let params = block
                        .params
                        .iter()
                        .map(|id| format!("%{id}: {}", self.type_name(self.values[*id].ty)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    write!(out, " ({params})").unwrap();
                }
                out.push_str(":\n");
                for instruction in &block.instructions {
                    writeln!(out, "    {}", self.dump_instruction(instruction)).unwrap();
                }
                if let Some(term) = &block.terminator {
                    writeln!(out, "    {}", self.dump_terminator(term)).unwrap();
                }
            }
            out.push_str("}\n");
        }
        out
    }

    fn dump_instruction(&self, instruction: &Instruction) -> String {
        match instruction {
            Instruction::IntConst {
                result, ty, value, ..
            } => format!("%{result} = int.const {} {value}", self.type_name(*ty)),
            Instruction::FloatConst {
                result, ty, value, ..
            } => format!("%{result} = float.const {} {value}", self.type_name(*ty)),
            Instruction::CheckedInt {
                result,
                op,
                address,
                lhs,
                rhs,
                volatile,
                ..
            } => format!(
                "%{result} = checked.{}{} {}, {}, {}",
                op.opcode(),
                if *volatile { ".volatile" } else { "" },
                self.dump_operand(address),
                self.dump_operand(lhs),
                self.dump_operand(rhs),
            ),
            Instruction::IntBin {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => format!(
                "%{result} = {} {}, {}{}",
                op.opcode(),
                self.dump_operand(lhs),
                self.dump_operand(rhs),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::IntUn {
                result,
                op,
                value,
                ty,
                ..
            } => format!(
                "%{result} = {} {}{}",
                op.opcode(),
                self.dump_operand(value),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::IntCmp {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => format!(
                "%{result} = {} {}, {}{}",
                op.opcode(),
                self.dump_operand(lhs),
                self.dump_operand(rhs),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::FloatBin {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => format!(
                "%{result} = {} {}, {}{}",
                op.opcode(),
                self.dump_operand(lhs),
                self.dump_operand(rhs),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::FloatNeg {
                result, value, ty, ..
            } => format!(
                "%{result} = fneg {}{}",
                self.dump_operand(value),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::FloatCmp {
                result,
                op,
                lhs,
                rhs,
                ty,
                ..
            } => format!(
                "%{result} = {} {}, {}{}",
                op.opcode(),
                self.dump_operand(lhs),
                self.dump_operand(rhs),
                ty.map(|ty| format!(" : {}", self.type_name(ty)))
                    .unwrap_or_default()
            ),
            Instruction::FpConvert {
                result,
                value,
                target,
                ..
            } => format!(
                "%{result} = fp.convert {} to {}",
                self.dump_operand(value),
                self.type_name(*target)
            ),
            Instruction::IntToFloat {
                result,
                value,
                target,
                ..
            } => format!(
                "%{result} = int.to_fp {} to {}",
                self.dump_operand(value),
                self.type_name(*target)
            ),
            Instruction::FloatToInt {
                result,
                value,
                target,
                ..
            } => format!(
                "%{result} = fp.to_int {} to {}",
                self.dump_operand(value),
                self.type_name(*target)
            ),
            Instruction::FloatToBool { result, value, .. } => {
                format!("%{result} = fp.to_bool {}", self.dump_operand(value))
            }
            Instruction::SizeOf {
                result,
                source,
                target,
                ..
            } => format!(
                "%{result} = size.of {} to {}",
                self.type_name(*source),
                self.type_name(*target)
            ),
            Instruction::AlignOf {
                result,
                source,
                target,
                ..
            } => format!(
                "%{result} = align.of {} to {}",
                self.type_name(*source),
                self.type_name(*target)
            ),
            Instruction::Add {
                result, lhs, rhs, ..
            }
            | Instruction::Sub {
                result, lhs, rhs, ..
            }
            | Instruction::Mul {
                result, lhs, rhs, ..
            } => format!(
                "%{} = {} {}, {}",
                result,
                match instruction {
                    Instruction::Add { .. } => "add",
                    Instruction::Sub { .. } => "sub",
                    _ => "mul",
                },
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::CompareLt {
                result, lhs, rhs, ..
            } => format!(
                "%{} = cmp.slt {}, {}",
                result,
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::CompareEq {
                result, lhs, rhs, ..
            } => format!(
                "%{} = cmp.eq {}, {}",
                result,
                self.dump_operand(lhs),
                self.dump_operand(rhs)
            ),
            Instruction::Alloca {
                result, element, ..
            } => format!("%{result} = alloca {}", self.type_name(*element)),
            Instruction::ArrayAlloca {
                result,
                element,
                count,
                ..
            } => format!(
                "%{result} = alloca.array {}, {}",
                self.type_name(*element),
                self.dump_operand(count)
            ),
            Instruction::StackSave { result, .. } => format!("%{result} = stack.save"),
            Instruction::StackRestore { token, .. } => {
                format!("stack.restore {}", self.dump_operand(token))
            }
            Instruction::IntConvert {
                result,
                value,
                target,
                ..
            } => format!(
                "%{result} = int.convert {} to {}",
                self.dump_operand(value),
                self.type_name(*target)
            ),
            Instruction::Load {
                result,
                address,
                volatile,
                ..
            } => format!(
                "%{} = load{} {}",
                result,
                if *volatile { ".volatile" } else { "" },
                self.dump_operand(address)
            ),
            Instruction::ArcLocal { op, value, .. } => format!("{} {:?}", op.mnemonic(), value),
            Instruction::ArcSlot { address, op, .. } => {
                format!("{} {:?} {:?}", op.mnemonic(), address, op.value())
            }
            Instruction::ArcField { address, op, .. } => {
                format!("arc.field {:?} {:?}", address, op)
            }
            Instruction::Store {
                address,
                value,
                volatile,
                ..
            } => format!(
                "store{} {}, {}",
                if *volatile { ".volatile" } else { "" },
                self.dump_operand(address),
                self.dump_operand(value)
            ),
            Instruction::BitfieldLoad {
                result,
                address,
                ty,
                bit_offset,
                bit_width,
                signed,
                ..
            } => format!(
                "%{result} = bitfield.load {}, {}, {bit_offset}, {bit_width}{}",
                self.dump_operand(address),
                self.type_name(*ty),
                if *signed { " signed" } else { "" }
            ),
            Instruction::BitfieldStore {
                address,
                value,
                ty,
                bit_offset,
                bit_width,
                ..
            } => format!(
                "bitfield.store {}, {}, {}, {bit_offset}, {bit_width}",
                self.dump_operand(address),
                self.dump_operand(value),
                self.type_name(*ty)
            ),
            Instruction::GlobalAddress { result, global, .. } => {
                format!("%{result} = global.address @g{global}")
            }
            Instruction::FieldAddress {
                result,
                base,
                field,
                ..
            } => format!(
                "%{result} = field.address {}, {field}",
                self.dump_operand(base)
            ),
            Instruction::ArrayDecay {
                result, address, ..
            } => format!("%{result} = array.decay {}", self.dump_operand(address)),
            Instruction::NullPointer { result, .. } => format!("%{result} = null.ptr"),
            Instruction::PtrIntCast { result, value, .. } => {
                format!("%{result} = ptr.int.cast {}", self.dump_operand(value))
            }
            Instruction::PtrCast { result, value, .. } => {
                format!("%{result} = ptr.cast {}", self.dump_operand(value))
            }
            Instruction::PtrOffset {
                result,
                base,
                index,
                ..
            } => format!(
                "%{result} = ptr.offset {}, {}",
                self.dump_operand(base),
                self.dump_operand(index)
            ),
            Instruction::CallBlock {
                result,
                callee,
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|a| self.dump_operand(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!("call.block {}({args})", self.dump_operand(callee));
                match result {
                    Some(id) => format!("%{id} = {call}"),
                    None => call,
                }
            }
            Instruction::FnAddress {
                result, function, ..
            } => format!("%{result} = fn.address @f{function}"),
            Instruction::VaStart { list, .. } => format!("va.start %v{list}"),
            Instruction::VaArg { result, list, .. } => format!("%{result} = va.arg %v{list}"),
            Instruction::VaCopy { dst, src, .. } => format!("va.copy %v{dst}, %v{src}"),
            Instruction::InlineAsm { template, .. } => format!("asm {template:?}"),
            Instruction::VaEnd { list, .. } => format!("va.end %v{list}"),
            Instruction::CallIndirect {
                result,
                callee,
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|a| self.dump_operand(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!("call.indirect {}({args})", self.dump_operand(callee));
                match result {
                    Some(id) => format!("%{id} = {call}"),
                    None => call,
                }
            }
            Instruction::Call {
                result,
                function,
                args,
                ..
            } => {
                let args = args
                    .iter()
                    .map(|a| self.dump_operand(a))
                    .collect::<Vec<_>>()
                    .join(", ");
                match result {
                    Some(id) => format!(
                        "%{} = call @{}#{}({})",
                        id,
                        self.functions
                            .get(*function)
                            .map(|f| f.name.as_str())
                            .unwrap_or("<missing>"),
                        function,
                        args
                    ),
                    None => format!(
                        "call @{}#{}({})",
                        self.functions
                            .get(*function)
                            .map(|f| f.name.as_str())
                            .unwrap_or("<missing>"),
                        function,
                        args
                    ),
                }
            }
            Instruction::AtomicInit {
                volatile,
                address,
                value,
                ..
            } => format!(
                "atomic.init{} {}, {}",
                if *volatile { ".volatile" } else { "" },
                self.dump_operand(address),
                self.dump_operand(value)
            ),
            Instruction::AtomicLoad {
                result, address, ..
            } => format!("%{result} = atomic.load {}", self.dump_operand(address)),
            Instruction::AtomicFence { order, scope, .. } => {
                format!("atomic.fence {scope:?} order {}", order.llvm_name())
            }
            Instruction::AtomicStore { address, value, .. } => format!(
                "atomic.store {}, {}",
                self.dump_operand(address),
                self.dump_operand(value)
            ),
            Instruction::AtomicRmw {
                result,
                op,
                address,
                value,
                ..
            } => format!(
                "%{result} = atomic.rmw {} {}, {}",
                op.text_name(),
                self.dump_operand(address),
                self.dump_operand(value)
            ),
            Instruction::AtomicCmpXchg {
                result,
                weak,
                address,
                expected,
                desired,
                ..
            } => format!(
                "%{result} = atomic.cmpxchg {} {}, {}, {}",
                if *weak { "weak" } else { "strong" },
                self.dump_operand(address),
                self.dump_operand(expected),
                self.dump_operand(desired)
            ),
        }
    }
    fn dump_operand(&self, operand: &Operand) -> String {
        match operand {
            Operand::Value(id) => format!("%{id}"),
            Operand::I32(v) => v.to_string(),
            Operand::Bool(v) => v.to_string(),
        }
    }
    fn dump_terminator(&self, term: &Terminator) -> String {
        match term {
            Terminator::Return(v) => format!(
                "return{}",
                v.as_ref()
                    .map(|v| format!(" {}", self.dump_operand(v)))
                    .unwrap_or_default()
            ),
            Terminator::Branch {
                condition,
                then_block,
                then_args,
                else_block,
                else_args,
            } => format!(
                "branch {}, {}, {}",
                self.dump_operand(condition),
                self.dump_edge(*then_block, then_args),
                self.dump_edge(*else_block, else_args)
            ),
            Terminator::Jump { target, args } => format!("jump {}", self.dump_edge(*target, args)),
            Terminator::AsmGoto {
                template,
                fallthrough,
                targets,
                ..
            } => format!("asm.goto {template:?} ^b{fallthrough} {targets:?}"),
            Terminator::Unreachable => "unreachable".into(),
        }
    }

    fn dump_edge(&self, target: BlockId, args: &[Operand]) -> String {
        if args.is_empty() {
            format!("bb{target}")
        } else {
            format!(
                "bb{target}({})",
                args.iter()
                    .map(|arg| self.dump_operand(arg))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }
}

/// Parses the frozen `[-]DECIMAL` payload of `int.const` into an `i128`, which
/// covers every C1 width. `None` means the text is not a decimal integer or
/// does not fit, which only the target-aware stage can decide once widths are
/// known.
pub fn parse_decimal_integer(value: &str) -> Option<i128> {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<i128>().ok()
}

/// Validates the frozen `DECIMAL_FLOAT` payload: `digits "." [digits] [exp]`
/// or `digits exp`, with no sign, hex, NaN or infinity spelling. The payload is
/// only checked for shape and host-representability here; the target format
/// decides rounding and overflow in the target-aware stage.
pub fn is_finite_decimal_float(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    let mantissa_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == mantissa_start {
        return false;
    }
    let mut decimal_point = false;
    if index < bytes.len() && bytes[index] == b'.' {
        decimal_point = true;
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    }
    let mut exponent = false;
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        exponent = true;
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let exponent_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exponent_start {
            return false;
        }
    }
    if index != bytes.len() || (!decimal_point && !exponent) {
        return false;
    }
    value.parse::<f64>().is_ok_and(f64::is_finite)
}

fn is_float_const_spelling(ty: Option<&Type>, value: &str) -> bool {
    if ty != Some(&Type::CLongDouble) {
        return is_finite_decimal_float(value);
    }
    let (mantissa, exponent, radix) =
        if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
            let Some((mantissa, exponent)) = hex.split_once(['p', 'P']) else {
                return false;
            };
            (mantissa, Some(exponent), 16)
        } else if let Some((mantissa, exponent)) = value.split_once(['e', 'E']) {
            (mantissa, Some(exponent), 10)
        } else {
            if !value.contains('.') {
                return false;
            }
            (value, None, 10)
        };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    !(whole.is_empty() && fraction.is_empty())
        && whole.chars().chain(fraction.chars()).all(|c| c.is_digit(radix))
        && exponent.is_none_or(|exponent| {
            let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
        })
}

pub fn instruction_origin(instruction: &Instruction) -> Option<&SourceOrigin> {
    match instruction {
        Instruction::IntConvert { origin, .. }
        | Instruction::IntConst { origin, .. }
        | Instruction::FloatConst { origin, .. }
        | Instruction::CheckedInt { origin, .. }
        | Instruction::IntBin { origin, .. }
        | Instruction::IntUn { origin, .. }
        | Instruction::IntCmp { origin, .. }
        | Instruction::FloatBin { origin, .. }
        | Instruction::FloatNeg { origin, .. }
        | Instruction::FloatCmp { origin, .. }
        | Instruction::FpConvert { origin, .. }
        | Instruction::IntToFloat { origin, .. }
        | Instruction::FloatToInt { origin, .. }
        | Instruction::FloatToBool { origin, .. }
        | Instruction::SizeOf { origin, .. }
        | Instruction::AlignOf { origin, .. }
        | Instruction::Add { origin, .. }
        | Instruction::Sub { origin, .. }
        | Instruction::Mul { origin, .. }
        | Instruction::CompareEq { origin, .. }
        | Instruction::CompareLt { origin, .. }
        | Instruction::Alloca { origin, .. }
        | Instruction::ArrayAlloca { origin, .. }
        | Instruction::StackSave { origin, .. }
        | Instruction::StackRestore { origin, .. }
        | Instruction::Load { origin, .. }
        | Instruction::ArcLocal { origin, .. }
        | Instruction::ArcSlot { origin, .. }
        | Instruction::ArcField { origin, .. }
        | Instruction::Store { origin, .. }
        | Instruction::BitfieldLoad { origin, .. }
        | Instruction::BitfieldStore { origin, .. }
        | Instruction::GlobalAddress { origin, .. }
        | Instruction::FieldAddress { origin, .. }
        | Instruction::ArrayDecay { origin, .. }
        | Instruction::NullPointer { origin, .. }
        | Instruction::PtrIntCast { origin, .. }
        | Instruction::PtrCast { origin, .. }
        | Instruction::PtrOffset { origin, .. }
        | Instruction::Call { origin, .. }
        | Instruction::CallBlock { origin, .. }
        | Instruction::FnAddress { origin, .. }
        | Instruction::CallIndirect { origin, .. }
        | Instruction::VaStart { origin, .. }
        | Instruction::VaArg { origin, .. }
        | Instruction::VaCopy { origin, .. }
        | Instruction::InlineAsm { origin, .. }
        | Instruction::VaEnd { origin, .. }
        | Instruction::AtomicInit { origin, .. }
        | Instruction::AtomicLoad { origin, .. }
        | Instruction::AtomicStore { origin, .. }
        | Instruction::AtomicRmw { origin, .. }
        | Instruction::AtomicFence { origin, .. }
        | Instruction::AtomicCmpXchg { origin, .. } => origin.as_ref(),
    }
}

fn instruction_value_operands(instruction: &Instruction) -> Vec<&ValueId> {
    match instruction {
        Instruction::VaStart { list, .. }
        | Instruction::VaArg { list, .. }
        | Instruction::VaEnd { list, .. } => vec![list],
        Instruction::VaCopy { dst, src, .. } => vec![dst, src],
        _ => Vec::new(),
    }
}

pub fn instruction_operands(instruction: &Instruction) -> Vec<&Operand> {
    match instruction {
        Instruction::IntConst { .. } | Instruction::FloatConst { .. } => Vec::new(),
        Instruction::CheckedInt {
            address, lhs, rhs, ..
        } => vec![address, lhs, rhs],
        Instruction::IntBin { lhs, rhs, .. }
        | Instruction::IntCmp { lhs, rhs, .. }
        | Instruction::FloatBin { lhs, rhs, .. }
        | Instruction::FloatCmp { lhs, rhs, .. }
        | Instruction::Add { lhs, rhs, .. }
        | Instruction::Sub { lhs, rhs, .. }
        | Instruction::Mul { lhs, rhs, .. }
        | Instruction::CompareEq { lhs, rhs, .. }
        | Instruction::CompareLt { lhs, rhs, .. } => vec![lhs, rhs],
        Instruction::IntUn { value, .. }
        | Instruction::FloatNeg { value, .. }
        | Instruction::IntConvert { value, .. }
        | Instruction::FpConvert { value, .. }
        | Instruction::IntToFloat { value, .. }
        | Instruction::FloatToInt { value, .. }
        | Instruction::FloatToBool { value, .. } => vec![value],
        Instruction::Alloca { .. } | Instruction::StackSave { .. } => Vec::new(),
        Instruction::ArrayAlloca { count, .. } => vec![count],
        Instruction::StackRestore { token, .. } => vec![token],
        Instruction::SizeOf { .. } | Instruction::AlignOf { .. } => Vec::new(),
        Instruction::Load { address, .. } => vec![address],
        Instruction::ArcLocal { value, .. } => vec![value],
        Instruction::ArcSlot { address, op, .. } => {
            std::iter::once(address).chain(op.value()).collect()
        }
        Instruction::ArcField { address, op, .. } => {
            let value = match op {
                ArcFieldOp::ReplaceOwned(value) | ArcFieldOp::ReplaceBorrowed(value) => Some(value),
                ArcFieldOp::Drop => None,
            };
            std::iter::once(address).chain(value).collect()
        }
        Instruction::Store { address, value, .. } => vec![address, value],
        Instruction::BitfieldLoad { address, .. } => vec![address],
        Instruction::BitfieldStore { address, value, .. } => vec![address, value],
        Instruction::GlobalAddress { .. } => Vec::new(),
        Instruction::FieldAddress { base, .. } => vec![base],
        Instruction::ArrayDecay { address, .. } => vec![address],
        Instruction::NullPointer { .. } => Vec::new(),
        Instruction::PtrCast { value, .. } | Instruction::PtrIntCast { value, .. } => vec![value],
        Instruction::PtrOffset { base, index, .. } => vec![base, index],
        Instruction::Call { args, .. } | Instruction::InlineAsm { args, .. } => {
            args.iter().collect()
        }
        Instruction::CallBlock { callee, args, .. }
        | Instruction::CallIndirect { callee, args, .. } => {
            let mut operands = Vec::with_capacity(args.len() + 1);
            operands.push(callee);
            operands.extend(args);
            operands
        }
        Instruction::VaStart { .. } | Instruction::VaEnd { .. } => Vec::new(),
        Instruction::VaArg { .. } => Vec::new(),
        Instruction::VaCopy { .. } => Vec::new(),
        Instruction::FnAddress { .. } => Vec::new(),
        Instruction::AtomicInit { address, value, .. }
        | Instruction::AtomicStore { address, value, .. }
        | Instruction::AtomicRmw { address, value, .. } => vec![address, value],
        Instruction::AtomicFence { .. } => Vec::new(),
        Instruction::AtomicLoad { address, .. } => vec![address],
        Instruction::AtomicCmpXchg {
            address,
            expected,
            desired,
            ..
        } => vec![address, expected, desired],
    }
}

pub fn instruction_results(instruction: &Instruction) -> Vec<ValueId> {
    match instruction {
        Instruction::Add { result, .. }
        | Instruction::Sub { result, .. }
        | Instruction::Mul { result, .. }
        | Instruction::CompareEq { result, .. }
        | Instruction::CompareLt { result, .. }
        | Instruction::Alloca { result, .. }
        | Instruction::ArrayAlloca { result, .. }
        | Instruction::StackSave { result, .. }
        | Instruction::IntConvert { result, .. }
        | Instruction::IntConst { result, .. }
        | Instruction::FloatConst { result, .. }
        | Instruction::CheckedInt { result, .. }
        | Instruction::IntBin { result, .. }
        | Instruction::IntUn { result, .. }
        | Instruction::IntCmp { result, .. }
        | Instruction::FloatBin { result, .. }
        | Instruction::FloatNeg { result, .. }
        | Instruction::FloatCmp { result, .. }
        | Instruction::FpConvert { result, .. }
        | Instruction::IntToFloat { result, .. }
        | Instruction::FloatToInt { result, .. }
        | Instruction::FloatToBool { result, .. }
        | Instruction::SizeOf { result, .. }
        | Instruction::AlignOf { result, .. }
        | Instruction::Load { result, .. }
        | Instruction::BitfieldLoad { result, .. }
        | Instruction::GlobalAddress { result, .. }
        | Instruction::FieldAddress { result, .. }
        | Instruction::ArrayDecay { result, .. }
        | Instruction::NullPointer { result, .. }
        | Instruction::PtrIntCast { result, .. }
        | Instruction::PtrCast { result, .. }
        | Instruction::PtrOffset { result, .. }
        | Instruction::FnAddress { result, .. } => vec![*result],
        Instruction::AtomicLoad { result, .. }
        | Instruction::AtomicRmw { result, .. }
        | Instruction::AtomicCmpXchg { result, .. } => vec![*result],
        Instruction::ArcLocal { .. }
        | Instruction::ArcSlot { .. }
        | Instruction::ArcField { .. }
        | Instruction::Store { .. } => Vec::new(),
        Instruction::BitfieldStore { .. } => Vec::new(),
        Instruction::AtomicInit { .. }
        | Instruction::AtomicStore { .. }
        | Instruction::AtomicFence { .. } => Vec::new(),
        Instruction::VaArg { result, .. } => vec![*result],
        Instruction::StackRestore { .. }
        | Instruction::VaStart { .. }
        | Instruction::VaCopy { .. }
        | Instruction::VaEnd { .. } => Vec::new(),
        Instruction::Call { result, .. }
        | Instruction::CallBlock { result, .. }
        | Instruction::CallIndirect { result, .. }
        | Instruction::InlineAsm { result, .. } => result.iter().copied().collect(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Module {
        let mut module = Module::new("add");
        let i32_ty = module.add_type(Type::I32);
        let mut function = Function {
            external: None,
            linkage: Linkage::External,
            name: "add".into(),
            signature: FunctionType {
                params: vec![i32_ty, i32_ty],
                result: i32_ty,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: Some(Terminator::Return(Some(Operand::I32(3)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: Some(SourceOrigin::new("add.tuzo", 1, 1)),
        };
        for index in 0..2 {
            function.params.push(module.add_value(Value {
                ty: i32_ty,
                kind: ValueKind::Parameter {
                    function: 0,
                    index,
                    noalias: false,
                },
                origin: Some(SourceOrigin::new("add.tuzo", 1, 5 + index as u32)),
            }));
        }
        module.functions.push(function);
        module
    }

    #[test]
    fn verifies_i8_conversions() {
        let mut module = sample();
        let i8_ty = module.add_type(Type::I8);
        let bool_ty = module.add_type(Type::Bool);
        let i32_ty = module.i32_type();
        let convert = |module: &mut Module, value: Operand, target: usize| {
            let index = module.functions[0].blocks[0].instructions.len();
            let result = module.add_value(Value {
                ty: target,
                kind: ValueKind::Instruction {
                    function: 0,
                    block: 0,
                    index,
                },
                origin: None,
            });
            module.functions[0].blocks[0]
                .instructions
                .push(Instruction::IntConvert {
                    result,
                    value,
                    target,
                    origin: None,
                });
            Operand::Value(result)
        };
        let narrow = convert(&mut module, Operand::I32(300), i8_ty);
        let wide = convert(&mut module, narrow.clone(), i32_ty);
        let truth = convert(&mut module, narrow, bool_ty);
        convert(&mut module, truth, i8_ty);
        module.functions[0].blocks[0].terminator = Some(Terminator::Return(Some(wide)));
        let result = module.verify();
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn verifies_minimal_function() {
        assert!(sample().verify().is_ok());
    }

    #[test]
    fn elides_only_adjacent_borrowed_self_assignment_to_same_arc_slot() {
        fn arc_slot_module(
            intervening_instruction: bool,
            rhs_is_loaded_value: bool,
            memory_barrier: bool,
        ) -> Module {
            let mut module = Module::new("arc_slot_self_assignment");
            let integer = module.add_type(Type::I32);
            let object = module.add_type(Type::Struct {
                name: "Object".into(),
                is_union: false,
                packed: false,
                align: None,
                fields: vec![StructField::new("value", integer)],
            });
            let object_ptr = module.add_type(Type::Pointer(object));
            let slot_ptr = module.add_type(Type::Pointer(object_ptr));
            let void = module.add_type(Type::Void);
            let mut function = Function {
                external: None,
                linkage: Linkage::External,
                name: "arc_slot_self_assignment".into(),
                signature: FunctionType {
                    params: Vec::new(),
                    result: void,
                    result_ownership: ResultOwnership::Unspecified,
                    variadic: false,
                },
                params: Vec::new(),
                blocks: vec![Block {
                    name: "entry".into(),
                    params: Vec::new(),
                    instructions: Vec::new(),
                    terminator: Some(Terminator::Return(None)),
                    origin: None,
                    terminator_origin: None,
                }],
                origin: None,
            };
            let add_value = |module: &mut Module, ty, index| {
                module.add_value(Value {
                    ty,
                    kind: ValueKind::Instruction {
                        function: 0,
                        block: 0,
                        index,
                    },
                    origin: None,
                })
            };
            let slot = add_value(&mut module, slot_ptr, 0);
            let initial = add_value(&mut module, object_ptr, 1);
            let loaded = add_value(&mut module, object_ptr, 3);
            let replacement = if rhs_is_loaded_value { loaded } else { initial };
            let mut instructions = vec![
                Instruction::Alloca {
                    result: slot,
                    element: object_ptr,
                    align: None,
                    origin: None,
                },
                Instruction::Alloca {
                    result: initial,
                    element: object,
                    align: None,
                    origin: None,
                },
                Instruction::ArcLocal {
                    op: ArcLocalOp::Acquire,
                    value: Operand::Value(initial),
                    origin: None,
                },
                Instruction::ArcSlot {
                    address: Operand::Value(slot),
                    op: ArcSlotOp::Init(Operand::Value(initial)),
                    origin: None,
                },
                Instruction::Load {
                    volatile: false,
                    result: loaded,
                    address: Operand::Value(slot),
                    origin: None,
                },
            ];
            if intervening_instruction {
                let integer = module.types.iter().position(|ty| *ty == Type::I32).unwrap();
                let constant = add_value(&mut module, integer, instructions.len());
                instructions.push(Instruction::IntConst {
                    result: constant,
                    ty: integer,
                    value: "1".into(),
                    origin: None,
                });
            }
            if memory_barrier {
                let integer = module.types.iter().position(|ty| *ty == Type::I32).unwrap();
                let storage_type = module.add_type(Type::Pointer(integer));
                let storage = add_value(&mut module, storage_type, instructions.len());
                let value = add_value(&mut module, integer, instructions.len() + 1);
                instructions.push(Instruction::Alloca {
                    result: storage,
                    element: integer,
                    align: None,
                    origin: None,
                });
                instructions.push(Instruction::IntConst {
                    result: value,
                    ty: integer,
                    value: "0".into(),
                    origin: None,
                });
                instructions.push(Instruction::Store {
                    volatile: false,
                    address: Operand::Value(storage),
                    value: Operand::Value(value),
                    origin: None,
                });
            }
            instructions.push(Instruction::ArcSlot {
                address: Operand::Value(slot),
                op: ArcSlotOp::ReplaceBorrowed(Operand::Value(replacement)),
                origin: None,
            });
            instructions.push(Instruction::ArcSlot {
                address: Operand::Value(slot),
                op: ArcSlotOp::Drop,
                origin: None,
            });
            function.blocks[0].instructions = instructions;
            module.functions.push(function);
            for (index, instruction) in module.functions[0].blocks[0]
                .instructions
                .iter()
                .enumerate()
            {
                for result in instruction_results(instruction) {
                    if let ValueKind::Instruction {
                        index: definition, ..
                    } = &mut module.values[result].kind
                    {
                        *definition = index;
                    }
                }
            }
            module
        }

        let mut matching = arc_slot_module(false, true, false);
        assert_eq!(matching.elide_arc_slot_self_assignments().unwrap(), 1);
        assert_eq!(matching.functions[0].blocks[0].instructions.len(), 6);
        assert!(matches!(
            matching.functions[0].blocks[0].instructions[4],
            Instruction::Load { .. }
        ));
        assert!(matches!(
            matching.values[2].kind,
            ValueKind::Instruction { index: 4, .. }
        ));
        assert!(matching.verify().is_ok());

        let mut pure_instruction = arc_slot_module(true, true, false);
        assert_eq!(
            pure_instruction.elide_arc_slot_self_assignments().unwrap(),
            1
        );
        assert!(pure_instruction.verify().is_ok());

        for (intervening, matching_rhs, memory_barrier) in
            [(false, false, false), (false, true, true)]
        {
            let mut nonmatching = arc_slot_module(intervening, matching_rhs, memory_barrier);
            let count = nonmatching.functions[0].blocks[0].instructions.len();
            assert_eq!(nonmatching.elide_arc_slot_self_assignments().unwrap(), 0);
            assert_eq!(nonmatching.functions[0].blocks[0].instructions.len(), count);
        }
    }

    #[test]
    fn rejects_by_value_aggregate_shapes_the_c4b_contract_refuses() {
        let mut module = Module::new("c4b_reject");
        let i32_ty = module.add_type(Type::I32);
        let zero_ty = module.add_type(Type::Array {
            element: i32_ty,
            length: 0,
        });
        let fam = module.add_type(Type::Struct {
            name: "Fam".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField::new("n", i32_ty),
                StructField::new("tail", zero_ty),
            ],
        });
        let storage_less = module.add_type(Type::Struct {
            name: "Hole".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField {
                name: String::new(),
                ty: i32_ty,
                bit_width: Some(0),
                align: None,
            }],
        });
        module.add_type(Type::Block(FunctionType {
            params: vec![fam],
            result: i32_ty,
            result_ownership: ResultOwnership::Unspecified,
            variadic: false,
        }));
        for (name, params, result) in [
            ("takes_fam", vec![fam], i32_ty),
            ("returns_hole", vec![i32_ty], storage_less),
        ] {
            module.functions.push(Function {
                external: Some(ExternalSymbol {
                    domain: "c".into(),
                    link_name: name.into(),
                    calling_convention: "c".into(),
                }),
                linkage: Linkage::External,
                name: name.into(),
                signature: FunctionType {
                    params,
                    result,
                    result_ownership: ResultOwnership::Unspecified,
                    variadic: false,
                },
                params: Vec::new(),
                blocks: Vec::new(),
                origin: None,
            });
        }
        let errors = module.verify().expect_err("by-value rejections");
        let messages: Vec<&str> = errors.iter().map(|error| error.message.as_str()).collect();
        assert!(
            messages
                .iter()
                .any(|message| message.contains("flexible array member")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("no storage")),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("Block ABI is not frozen")),
            "{messages:?}"
        );
    }

    #[test]
    fn rejects_add_with_non_i32_operand() {
        let mut module = sample();
        let bool_ty = module.add_type(Type::Bool);
        module.functions[0].signature.params[0] = bool_ty;
        module.values[0].ty = bool_ty;
        let i32_ty = module.types.iter().position(|ty| *ty == Type::I32).unwrap();
        let result = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::Add {
                result,
                lhs: Operand::Value(0),
                rhs: Operand::Value(1),
                origin: None,
            });
        let messages = module
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("operand type mismatch")));
    }

    #[test]
    fn rejects_invalid_integer_conversions() {
        for invalid in 0..4 {
            let mut module = sample();
            let i32_ty = module.values[0].ty;
            let bool_ty = module.add_type(Type::Bool);
            let pointer_ty = module.add_type(Type::Pointer(i32_ty));
            let target = match invalid {
                0 => pointer_ty,
                1 => usize::MAX,
                _ => bool_ty,
            };
            let value = if invalid == 2 {
                module.functions[0].signature.params[0] = pointer_ty;
                module.values[0].ty = pointer_ty;
                Operand::Value(0)
            } else {
                Operand::I32(2)
            };
            let result = module.add_value(Value {
                ty: if matches!(invalid, 1 | 3) {
                    i32_ty
                } else {
                    target
                },
                kind: ValueKind::Instruction {
                    function: 0,
                    block: 0,
                    index: 0,
                },
                origin: None,
            });
            module.functions[0].blocks[0]
                .instructions
                .push(Instruction::IntConvert {
                    result,
                    value,
                    target,
                    origin: None,
                });
            let errors = module.verify().unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|error| error.message.contains(if invalid == 3 {
                        "result value"
                    } else {
                        "int.convert requires"
                    })),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_globals() {
        for invalid in 0..3 {
            let mut module = sample();
            let i8_ty = module.add_type(Type::I8);
            let mut bytes = b"hi\0".to_vec();
            if invalid == 0 {
                bytes.pop();
                module.globals.push(Global {
                    data: GlobalData::Bytes(bytes),
                    origin: None,
                });
                let messages = module
                    .verify()
                    .unwrap_err()
                    .into_iter()
                    .map(|error| error.message)
                    .collect::<Vec<_>>();
                assert!(messages
                    .iter()
                    .any(|message| message.contains("NUL-terminated")));
                continue;
            }
            module.globals.push(Global {
                data: GlobalData::Bytes(bytes),
                origin: None,
            });
            let (result_ty, global) = if invalid == 1 {
                (module.add_type(Type::Pointer(i8_ty)), 5)
            } else {
                (module.add_type(Type::Bool), 0)
            };
            let result = module.add_value(Value {
                ty: result_ty,
                kind: ValueKind::Instruction {
                    function: 0,
                    block: 0,
                    index: 0,
                },
                origin: None,
            });
            module.functions[0].blocks[0]
                .instructions
                .push(Instruction::GlobalAddress {
                    result,
                    global,
                    origin: None,
                });
            let messages = module
                .verify()
                .unwrap_err()
                .into_iter()
                .map(|error| error.message)
                .collect::<Vec<_>>();
            assert!(messages
                .iter()
                .any(|message| message.contains(if invalid == 1 {
                    "missing global"
                } else {
                    "interned pointer type of the global"
                })));
        }
    }

    #[test]
    fn rejects_invalid_c3c_global_initializers() {
        for invalid in 0..6 {
            let mut module = sample();
            let c_int = module.add_type(Type::CInt);
            let c_char = module.add_type(Type::CChar);
            let pair = module.add_type(Type::Struct {
                name: "Pair".into(),
                is_union: false,
                packed: false,
                align: None,
                fields: vec![
                    StructField {
                        name: "x".into(),
                        ty: c_int,
                        bit_width: None,
                        align: None,
                    },
                    StructField {
                        name: "y".into(),
                        ty: c_int,
                        bit_width: None,
                        align: None,
                    },
                ],
            });
            let (ty, init, expected) = match invalid {
                0 => (
                    c_char,
                    vec![GlobalItem::I32(300)],
                    "outside the 8-bit range",
                ),
                1 => (
                    pair,
                    vec![GlobalItem::Aggregate(vec![GlobalItem::I32(1)])],
                    "initializes 1 of 2 fields",
                ),
                2 => (
                    c_int,
                    vec![GlobalItem::F32(1.5f32.to_bits())],
                    "requires a c_float field",
                ),
                3 => (
                    module.add_type(Type::Array {
                        element: c_int,
                        length: 3,
                    }),
                    vec![GlobalItem::I32(1), GlobalItem::Zero],
                    "initializes 2 of 3 elements",
                ),
                4 => (
                    module.add_type(Type::Pointer(c_int)),
                    vec![GlobalItem::Address(GlobalRef::Global(9))],
                    "references a missing global",
                ),
                _ => (
                    module.add_type(Type::Bool),
                    vec![GlobalItem::I64(2)],
                    "boolean initializer outside 0/1",
                ),
            };
            module.globals.push(Global {
                data: GlobalData::Symbol(GlobalSymbol {
                    name: "g".into(),
                    ty,
                    linkage: Linkage::External,
                    thread_local: false,
                    align: None,
                    init,
                }),
                origin: None,
            });
            let messages = module
                .verify()
                .unwrap_err()
                .into_iter()
                .map(|error| error.message)
                .collect::<Vec<_>>();
            assert!(
                messages.iter().any(|message| message.contains(expected)),
                "{invalid}: {messages:?}"
            );
        }
    }

    #[test]
    fn rejects_pointer_comparison_with_integer() {
        let mut module = sample();
        let i32_ty = module.values[0].ty;
        let pointer_ty = module.add_type(Type::Pointer(i32_ty));
        let bool_ty = module.add_type(Type::Bool);
        module.functions[0].signature.params[0] = pointer_ty;
        module.values[0].ty = pointer_ty;
        let result = module.add_value(Value {
            ty: bool_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::CompareEq {
                result,
                lhs: Operand::Value(0),
                rhs: Operand::I32(0),
                origin: None,
            });
        let messages = module
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("cmp.eq requires")));
    }

    #[test]
    fn rejects_duplicate_and_invalid_types() {
        let mut duplicate = sample();
        duplicate.add_type(Type::I32);
        assert!(duplicate
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("duplicates")));

        let mut void_pointer = Module::new("void-pointer");
        void_pointer.add_type(Type::Void);
        void_pointer.add_type(Type::Pointer(0));
        assert!(void_pointer.verify().is_ok());

        let mut forward_pointer = Module::new("forward-pointer");
        forward_pointer.add_type(Type::I32);
        forward_pointer.add_type(Type::Pointer(5));
        assert!(forward_pointer
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("must reference an earlier type")));
    }

    fn struct_module() -> Module {
        let mut module = Module::new("structs");
        let i32_ty = module.add_type(Type::I32);
        let point = module.add_type(Type::Struct {
            name: "Point".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "x".into(),
                    ty: i32_ty,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "y".into(),
                    ty: i32_ty,
                    bit_width: None,
                    align: None,
                },
            ],
        });
        let point_ptr = module.add_type(Type::Pointer(point));
        let i32_ptr = module.add_type(Type::Pointer(i32_ty));
        module.functions.push(Function {
            external: None,
            linkage: Linkage::External,
            name: "main".into(),
            signature: FunctionType {
                params: Vec::new(),
                result: i32_ty,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: Vec::new(),
                terminator: Some(Terminator::Return(Some(Operand::I32(0)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: None,
        });
        let alloca = module.add_value(Value {
            ty: point_ptr,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        let field = module.add_value(Value {
            ty: i32_ptr,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 1,
            },
            origin: None,
        });
        module.functions[0].blocks[0].instructions = vec![
            Instruction::Alloca {
                result: alloca,
                element: point,
                align: None,
                origin: None,
            },
            Instruction::FieldAddress {
                result: field,
                base: Operand::Value(alloca),
                field: 1,
                origin: None,
            },
        ];
        module
    }

    #[test]
    fn class_ivar_can_reference_later_native_record_storage() {
        let mut module = Module::new("class-record");
        let class = module.add_type(Type::Struct {
            name: "@class Box".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("records", 3)],
        });
        let int = module.add_type(Type::CInt);
        let record = module.add_type(Type::Struct {
            name: "Record".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("value", int)],
        });
        module.add_type(Type::Array {
            element: record,
            length: 2,
        });
        module.verify().unwrap();

        // An earlier type may be completed after the forward class field was
        // validated; repeat verification against the completed type graph.
        let Type::Struct { fields, .. } = &mut module.types[record] else {
            unreachable!();
        };
        fields[0].ty = class;
        assert!(module.verify().unwrap_err().iter().any(|error| error
            .message
            .contains("by-value storage cycle")));
    }

    #[test]
    fn accepts_later_native_record_fields_and_arrays_but_rejects_storage_cycles() {
        let int = 0;
        let mut module = Module::new("forward-records");
        module.add_type(Type::CInt);
        let surface = module.add_type(Type::Struct {
            name: "SDL_Surface".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("clip_rect", 3), StructField::new("rects", 4)],
        });
        module.add_type(Type::Pointer(surface));
        let rect = module.add_type(Type::Struct {
            name: "SDL_Rect".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("x", int)],
        });
        module.add_type(Type::Array { element: rect, length: 2 });
        assert!(module.verify().is_ok());
        assert_eq!(crate::aggregate_layout(&module, surface, DataModel::host()).unwrap().size, 12);

        let mut cyclic = Module::new("record-cycle");
        let a = cyclic.add_type(Type::Struct {
            name: "A".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("b", 1)],
        });
        cyclic.add_type(Type::Struct {
            name: "B".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("a", a)],
        });
        assert!(cyclic.verify().unwrap_err()[0].message.contains("by-value storage cycle"));
    }

    #[test]
    fn verifies_struct_types_and_field_addresses() {
        assert!(struct_module().verify().is_ok());

        let mut unnamed = struct_module();
        unnamed.types[1] = Type::Struct {
            name: " ".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField {
                name: "x".into(),
                ty: 0,
                bit_width: None,
                align: None,
            }],
        };
        let mut empty = Module::new("empty");
        empty.add_type(Type::Struct {
            name: "Empty".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: Vec::new(),
        });
        let mut duplicate = Module::new("duplicate");
        duplicate.add_type(Type::I32);
        duplicate.add_type(Type::Struct {
            name: "Twice".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![
                StructField {
                    name: "x".into(),
                    ty: 0,
                    bit_width: None,
                    align: None,
                },
                StructField {
                    name: "x".into(),
                    ty: 0,
                    bit_width: None,
                    align: None,
                },
            ],
        });
        let mut unnamed_field = Module::new("unnamed-field");
        unnamed_field.add_type(Type::I32);
        unnamed_field.add_type(Type::Struct {
            name: "Anon".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField {
                name: String::new(),
                ty: 0,
                bit_width: None,
                align: None,
            }],
        });
        let mut forward = Module::new("forward");
        forward.add_type(Type::Struct {
            name: "A".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("b", 1)],
        });
        forward.add_type(Type::Struct {
            name: "B".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField::new("a", 0)],
        });
        let mut void_field = Module::new("void-field");
        void_field.add_type(Type::Void);
        void_field.add_type(Type::Struct {
            name: "Hole".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField {
                name: "x".into(),
                ty: 0,
                bit_width: None,
                align: None,
            }],
        });
        for (module, expected) in [
            (unnamed, "requires a name"),
            (empty, "requires at least one field"),
            (duplicate, "repeats field `x`"),
            (
                unnamed_field,
                "anonymous member 0 must be a struct or union",
            ),
            (forward, "by-value storage cycle"),
            (void_field, "cannot be void"),
        ] {
            assert!(
                module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{expected}"
            );
        }

        let mut bad_base = struct_module();
        bad_base.functions[0].blocks[0].instructions[1] = Instruction::FieldAddress {
            result: 1,
            base: Operand::I32(1),
            field: 0,
            origin: None,
        };
        let mut bad_field = struct_module();
        if let Instruction::FieldAddress { field, .. } =
            &mut bad_field.functions[0].blocks[0].instructions[1]
        {
            *field = 9;
        }
        let mut bad_result = struct_module();
        bad_result.values[1].ty = 0;
        for (module, expected) in [
            (bad_base, "pointer to a struct with an in-range field"),
            (bad_field, "pointer to a struct with an in-range field"),
            (bad_result, "expected"),
        ] {
            assert!(
                module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{expected}"
            );
        }
    }

    fn pointer_module() -> Module {
        let mut module = Module::new("pointers");
        module.add_type(Type::Void);
        module.add_type(Type::I32);
        let void_ptr = module.add_type(Type::Pointer(0));
        let i32_ptr = module.add_type(Type::Pointer(1));
        let null = module.add_value(Value {
            ty: void_ptr,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        let casted = module.add_value(Value {
            ty: i32_ptr,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 1,
            },
            origin: None,
        });
        module.functions.push(Function {
            external: None,
            linkage: Linkage::External,
            name: "main".into(),
            signature: FunctionType {
                params: Vec::new(),
                result: 1,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: vec![
                    Instruction::NullPointer {
                        result: null,
                        pointer: void_ptr,
                        origin: None,
                    },
                    Instruction::PtrCast {
                        result: casted,
                        value: Operand::Value(null),
                        target: i32_ptr,
                        origin: None,
                    },
                ],
                terminator: Some(Terminator::Return(Some(Operand::I32(0)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: None,
        });
        module
    }

    #[test]
    fn verifies_null_pointers_and_pointer_casts() {
        assert!(pointer_module().verify().is_ok());

        let mut null_of_int = pointer_module();
        null_of_int.functions[0].blocks[0].instructions[0] = Instruction::NullPointer {
            result: 0,
            pointer: 1,
            origin: None,
        };
        let mut null_result = pointer_module();
        null_result.values[0].ty = 1;
        let mut cast_of_int = pointer_module();
        cast_of_int.functions[0].blocks[0].instructions[1] = Instruction::PtrCast {
            result: 1,
            value: Operand::I32(1),
            target: 3,
            origin: None,
        };
        let mut cast_to_int = pointer_module();
        cast_to_int.functions[0].blocks[0].instructions[1] = Instruction::PtrCast {
            result: 1,
            value: Operand::Value(0),
            target: 1,
            origin: None,
        };
        let mut cast_result = pointer_module();
        cast_result.values[1].ty = 1;
        for (module, expected) in [
            (
                null_of_int,
                "null.ptr requires a pointer, function, block or nullptr_t type",
            ),
            (null_result, "expected"),
            (
                cast_of_int,
                "ptr.cast requires pointer, function or block operands",
            ),
            (
                cast_to_int,
                "ptr.cast requires pointer, function or block operands",
            ),
            (cast_result, "expected"),
        ] {
            assert!(
                module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{expected}"
            );
        }

        let mut void_load = pointer_module();
        let loaded = void_load.add_value(Value {
            ty: 1,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 2,
            },
            origin: None,
        });
        void_load.functions[0].blocks[0]
            .instructions
            .push(Instruction::Load {
                volatile: false,
                result: loaded,
                address: Operand::Value(0),
                origin: None,
            });
        let mut void_store = pointer_module();
        void_store.functions[0].blocks[0]
            .instructions
            .push(Instruction::Store {
                volatile: false,
                address: Operand::Value(0),
                value: Operand::I32(7),
                origin: None,
            });
        for (module, expected) in [
            (void_load, "load from a void pointer is invalid"),
            (void_store, "store through a void pointer is invalid"),
        ] {
            assert!(
                module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{expected}"
            );
        }
    }

    fn offset_module() -> Module {
        let mut module = pointer_module();
        module.add_type(Type::Bool);
        let offset = module.add_value(Value {
            ty: 3,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 2,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::PtrOffset {
                result: offset,
                base: Operand::Value(1),
                index: Operand::I32(2),
                origin: None,
            });
        module
    }

    #[test]
    fn verifies_pointer_offsets_and_pointer_comparisons() {
        assert!(offset_module().verify().is_ok());

        let mut literal_base = offset_module();
        if let Instruction::PtrOffset { base, .. } =
            &mut literal_base.functions[0].blocks[0].instructions[2]
        {
            *base = Operand::I32(1);
        }
        let mut void_base = offset_module();
        if let Instruction::PtrOffset { base, .. } =
            &mut void_base.functions[0].blocks[0].instructions[2]
        {
            *base = Operand::Value(0);
        }
        let mut bad_index = offset_module();
        if let Instruction::PtrOffset { index, .. } =
            &mut bad_index.functions[0].blocks[0].instructions[2]
        {
            *index = Operand::Bool(true);
        }
        let mut bad_result = offset_module();
        bad_result.values[2].ty = 1;
        for (module, expected) in [
            (literal_base, "ptr.offset base must be a pointer"),
            (void_base, "ptr.offset cannot scale a void pointer"),
            (bad_index, "operand type mismatch"),
            (bad_result, "expected"),
        ] {
            assert!(
                module
                    .verify()
                    .unwrap_err()
                    .iter()
                    .any(|error| error.message.contains(expected)),
                "{expected}"
            );
        }

        let mut less = offset_module();
        let bool_value = less.add_value(Value {
            ty: 4,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 3,
            },
            origin: None,
        });
        less.functions[0].blocks[0]
            .instructions
            .push(Instruction::CompareLt {
                result: bool_value,
                lhs: Operand::Value(1),
                rhs: Operand::Value(2),
                origin: None,
            });
        let errors = less.verify();
        assert!(errors.is_ok(), "{errors:?}");

        let mut mixed = offset_module();
        let mixed_result = mixed.add_value(Value {
            ty: 4,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 3,
            },
            origin: None,
        });
        mixed.functions[0].blocks[0]
            .instructions
            .push(Instruction::CompareLt {
                result: mixed_result,
                lhs: Operand::Value(0),
                rhs: Operand::Value(1),
                origin: None,
            });
        assert!(mixed
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("cmp.slt requires matching")));
    }

    #[test]
    fn rejects_void_value_parameter_and_invalid_origin() {
        let mut module = sample();
        let void_ty = module.add_type(Type::Void);
        module.values[0].ty = void_ty;
        module.functions[0].origin = Some(SourceOrigin::new("", 0, 0));
        let messages = module
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages.iter().any(|message| message.contains("void type")));
        assert!(messages
            .iter()
            .any(|message| message.contains("invalid source origin")));

        let mut void_parameter = sample();
        let void_ty = void_parameter.add_type(Type::Void);
        void_parameter.functions[0].signature.params[0] = void_ty;
        void_parameter.values[0].ty = void_ty;
        let messages = void_parameter
            .verify()
            .unwrap_err()
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("void parameters")));
    }

    #[test]
    fn rejects_duplicate_function_names() {
        let mut module = sample();
        module.functions.push(module.functions[0].clone());
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("duplicate function name")));
    }

    #[test]
    fn dump_is_stable_and_has_no_addresses() {
        let dump = sample().dump();
        assert_eq!(dump, "module add\nfn @add#0 (i32 %arg0, i32 %arg1) -> i32 {\n  bb0 (entry):\n    return 3\n}\n");
        assert!(!dump.contains("0x"));
    }

    #[test]
    fn instruction_metadata_is_block_local() {
        let mut module = Module::new("blocks");
        let i32_ty = module.add_type(Type::I32);
        let first = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        let second = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 1,
                index: 0,
            },
            origin: None,
        });
        module.functions.push(Function {
            external: None,
            linkage: Linkage::External,
            name: "blocks".into(),
            signature: FunctionType {
                params: Vec::new(),
                result: i32_ty,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: Vec::new(),
            blocks: vec![
                Block {
                    name: "entry".into(),
                    params: Vec::new(),
                    instructions: vec![Instruction::Add {
                        result: first,
                        lhs: Operand::I32(1),
                        rhs: Operand::I32(2),
                        origin: None,
                    }],
                    terminator: Some(Terminator::Jump {
                        target: 1,
                        args: Vec::new(),
                    }),
                    origin: None,
                    terminator_origin: None,
                },
                Block {
                    name: "exit".into(),
                    params: Vec::new(),
                    instructions: vec![Instruction::Add {
                        result: second,
                        lhs: Operand::I32(3),
                        rhs: Operand::I32(4),
                        origin: None,
                    }],
                    terminator: Some(Terminator::Return(Some(Operand::Value(second)))),
                    origin: None,
                    terminator_origin: None,
                },
            ],
            origin: None,
        });
        assert!(module.verify().is_ok());
    }

    #[test]
    fn rejects_orphan_and_duplicate_definitions() {
        let mut module = sample();
        module.add_value(Value {
            ty: 0,
            kind: ValueKind::Parameter {
                function: 0,
                index: 2,
                noalias: false,
            },
            origin: None,
        });
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("got 0")));
        module.functions[0].params.push(2);
        module.functions[0].signature.params.push(0);
        assert!(module.verify().is_ok());
        module.functions[0].params.push(2);
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("got 2")));
    }

    #[test]
    fn rejects_use_before_definition_in_same_block() {
        let mut module = sample();
        let value = module.add_value(Value {
            ty: 0,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions[0].blocks[0]
            .instructions
            .push(Instruction::Add {
                result: value,
                lhs: Operand::Value(value),
                rhs: Operand::I32(1),
                origin: None,
            });
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("dominating definition")));
    }

    #[test]
    fn rejects_missing_terminator() {
        let mut module = sample();
        module.functions[0].blocks[0].terminator = None;
        let errors = module.verify().unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message == "block has no terminator"));
    }

    fn block_call_module() -> Module {
        let mut module = Module::new("block-call");
        let i32_ty = module.add_type(Type::I32);
        let block_ty = module.add_type(Type::Block(FunctionType {
            params: vec![i32_ty],
            result: i32_ty,
            result_ownership: ResultOwnership::Unspecified,
            variadic: false,
        }));
        let callee = module.add_value(Value {
            ty: block_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 0,
                noalias: false,
            },
            origin: None,
        });
        let argument = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 1,
                noalias: false,
            },
            origin: None,
        });
        let result = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Instruction {
                function: 0,
                block: 0,
                index: 0,
            },
            origin: None,
        });
        module.functions.push(Function {
            external: None,
            linkage: Linkage::External,
            name: "invoke".into(),
            signature: FunctionType {
                params: vec![block_ty, i32_ty],
                result: i32_ty,
                result_ownership: ResultOwnership::Unspecified,
                variadic: false,
            },
            params: vec![callee, argument],
            blocks: vec![Block {
                name: "entry".into(),
                params: Vec::new(),
                instructions: vec![Instruction::CallBlock {
                    result: Some(result),
                    callee: Operand::Value(callee),
                    args: vec![Operand::Value(argument)],
                    origin: None,
                }],
                terminator: Some(Terminator::Return(Some(Operand::Value(result)))),
                origin: None,
                terminator_origin: None,
            }],
            origin: None,
        });
        module
    }

    #[test]
    fn verifies_legal_block_call() {
        let module = block_call_module();
        assert!(module.verify().is_ok());
        assert!(module.dump().contains("call.block %0(%1)"));
    }

    #[test]
    fn rejects_block_call_with_wrong_arity() {
        let mut module = block_call_module();
        if let Instruction::CallBlock { args, .. } =
            &mut module.functions[0].blocks[0].instructions[0]
        {
            args.clear();
        }
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("block call argument count")));
    }

    #[test]
    fn rejects_non_block_call_callee() {
        let mut module = block_call_module();
        module.values[0].ty = 0;
        assert!(module
            .verify()
            .unwrap_err()
            .iter()
            .any(|error| error.message.contains("callee must have Block type")));
    }

    const C1_SIZE: &str = r#"tuir 0.2
module "c1-size"
types {
  type %t0 = c_int
  type %t1 = c_ulong
  type %t2 = c_double
  type %t3 = void
}
function @f0 "sizes" () -> %t1 {
  block ^b0 {
    %v0 = size.of %t2 to %t1
    %v1 = align.of %t0 to %t1
    %v2 = add %v0, %v1 : %t1
    return %v2
  }
}
"#;

    #[test]
    fn c1_accepts_large_unsigned_const_and_size_of() {
        let text = C1_SIZE.replace(
            "%v2 = add %v0, %v1 : %t1",
            "%v2 = add %v0, %v1 : %t1\n    %v3 = int.const %t1, 18446744073709551615\n    %v4 = add %v2, %v3 : %t1",
        );
        let module = parse_text(&text).unwrap().module;
        assert!(module.verify().is_ok(), "{:?}", module.verify());
    }

    #[test]
    fn rejects_negative_int_const_for_unsigned_type() {
        let text = C1_SIZE.replace(
            "%v2 = add %v0, %v1 : %t1",
            "%v2 = add %v0, %v1 : %t1\n    %v3 = int.const %t1, -1",
        );
        let error = parse_text(&text).unwrap_err();
        assert!(
            error.message.contains("negative for an unsigned type"),
            "{}",
            error.message
        );
    }

    #[test]
    fn rejects_size_of_with_non_size_t_result() {
        let text = C1_SIZE.replace("%v0 = size.of %t2 to %t1", "%v0 = size.of %t2 to %t0");
        let error = parse_text(&text).unwrap_err();
        assert!(
            error.message.contains("target size_t type"),
            "{}",
            error.message
        );
    }

    #[test]
    fn rejects_size_of_over_void() {
        let text = C1_SIZE.replace("%v0 = size.of %t2 to %t1", "%v0 = size.of %t3 to %t1");
        let error = parse_text(&text).unwrap_err();
        assert!(
            error.message.contains("accept only complete"),
            "{}",
            error.message
        );
    }
}

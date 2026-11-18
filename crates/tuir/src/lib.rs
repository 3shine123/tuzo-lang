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
    CFloat,
    CDouble,
    CLongDouble,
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
    /// Darwin arm64 `va_list` storage. It is an object type and may only be
    /// addressed through `ptr<va_list>` (C4c, `tuir 0.9`).
    VaList,
    /// A declared-but-unmodeled struct tag (C2d, `tuir 0.4`). It carries the C
    /// tag identity only: no layout, no size. The type is legal solely as a
    /// pointer pointee (`ptr<opaque "FILE">`), matching C's incomplete-type
    /// rule; by-value use is a verifier error.
    Opaque(String),
}

impl Type {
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
            Type::CSChar | Type::CShort | Type::CInt | Type::CLong | Type::CLongLong => {
                Some(true)
            }
            Type::CUChar | Type::CUShort | Type::CUInt | Type::CULong | Type::CULongLong => {
                Some(false)
            }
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
            Type::CFloat => "c_float",
            Type::CDouble => "c_double",
            Type::CLongDouble => "c_longdouble",
            Type::Pointer(_) => "ptr",
            Type::Block(_) => "block",
            Type::Function(_) => "func",
            Type::Struct { .. } => "struct",
            Type::Array { .. } => "array",
            Type::VaList => "va_list",
            Type::Opaque(_) => "opaque",
        }
    }
}

/// Target width in bits for the integer kinds a global initializer may target.
fn integer_bits(ty: &Type) -> Option<u32> {
    Some(match ty {
        Type::Bool | Type::I8 | Type::CChar | Type::CSChar | Type::CUChar => 8,
        Type::CShort | Type::CUShort => 16,
        Type::I32 | Type::CInt | Type::CUInt => 32,
        Type::I64
        | Type::CLong
        | Type::CULong
        | Type::CLongLong
        | Type::CULongLong => 64,
        _ => return None,
    })
}

/// A constant payload fits a width when it is representable either as the
/// signed or the unsigned value of that width; the stored bits are identical.
fn fits_integer_width(value: i64, bits: u32) -> bool {
    if bits >= 64 {
        return true;
    }
    let signed_min = -(1i64 << (bits - 1));
    let unsigned_max = (1i64 << bits) - 1;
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
    /// C `...`: calls may append extra operands after `params`, each already in
    /// its default-argument-promoted form. Variadic definitions, indirect
    /// calls and variadic function pointers are represented by the C4c slice.
    pub variadic: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValueKind {
    Parameter {
        function: FunctionId,
        index: usize,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Instruction {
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
        origin: Option<SourceOrigin>,
    },
    Load {
        result: ValueId,
        address: Operand,
        origin: Option<SourceOrigin>,
    },
    Store {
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
    }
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
    /// IEEE-754 binary32 payload bits (`tuir 0.7`).
    F32(u32),
    /// IEEE-754 binary64 payload bits (`tuir 0.7`).
    F64(u64),
    /// Zero-initialized value of whatever field or element this item lands on.
    Zero,
    Address(GlobalRef),
    /// Braced subobject initializer (`tuir 0.7`): array elements or struct
    /// fields in C order, validated recursively against the target type.
    Aggregate(Vec<GlobalItem>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalRef {
    Function(FunctionId),
    Global(usize),
}

impl Global {
    pub fn bytes(&self) -> Option<&[u8]> {
        match &self.data {
            GlobalData::Bytes(bytes) => Some(bytes),
            GlobalData::Symbol(_) | GlobalData::Extern(_) => None,
        }
    }

    pub fn symbol(&self) -> Option<&GlobalSymbol> {
        match &self.data {
            GlobalData::Bytes(_) | GlobalData::Extern(_) => None,
            GlobalData::Symbol(symbol) => Some(symbol),
        }
    }

    pub fn extern_symbol(&self) -> Option<&ExternGlobal> {
        match &self.data {
            GlobalData::Extern(symbol) => Some(symbol),
            GlobalData::Bytes(_) | GlobalData::Symbol(_) => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Module {
    pub name: String,
    pub types: Vec<Type>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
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
            values: Vec::new(),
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
                Type::Pointer(inner) if *inner >= type_id || *inner >= self.types.len() => {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!("pointer type {type_id} must reference an earlier type"),
                    });
                }
                Type::Block(signature) => {
                    self.verify_signature(type_id, signature, errors);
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
                    self.verify_signature(type_id, signature, errors);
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
                        if field.ty >= type_id || field.ty >= self.types.len() {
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
                            Type::Function(_) | Type::Block(_) => errors.push(VerifyError {
                                function: None,
                                block: None,
                                message: format!(
                                    "array type {type_id} cannot have a function element"
                                ),
                            }),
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
            if function.linkage != Linkage::External && function.external.is_some() {
                errors.push(VerifyError {
                    function: Some(function_id),
                    block: None,
                    message: "weak/internal linkage applies only to definitions".into(),
                });
            }
            self.verify_signature(function_id, &function.signature, errors);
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
            } else if self.types[value.ty] == Type::VaList {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("value {value_id} cannot hold va_list storage by value"),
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
                            message: format!(
                                "global {global_id} requires a complete object type"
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
        let Some(ty) = self.types.get(symbol.ty) else {
            errors.push(VerifyError {
                function: None,
                block: None,
                message: format!(
                    "global {global_id} references missing type {}",
                    symbol.ty
                ),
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
            _ => {}
        }
        // A single `zero` initializes the whole object regardless of shape.
        if symbol.init.len() == 1 && matches!(symbol.init[0], GlobalItem::Zero) {
            return;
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
                    if field.bit_width.is_some() && !matches!(item, GlobalItem::Zero) {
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
                    if matches!(self.types.get(field.ty), Some(Type::Array { length: 0, .. }))
                        && !matches!(item, GlobalItem::Zero)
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
                            message: format!(
                                "global {global_id} field `{}` {reason}",
                                field.name
                            ),
                        });
                    }
                }
            }
            Type::Array { element, length } => {
                if *length == 0 {
                    errors.push(VerifyError {
                        function: None,
                        block: None,
                        message: format!(
                            "global {global_id} cannot have a zero-length array type"
                        ),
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
                        message: format!(
                            "global {global_id} requires exactly one initializer"
                        ),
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
                    Some(bits) if fits_integer_width(*value as i64, bits) => Ok(()),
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
                Some(bits) if fits_integer_width(*value as i64, bits) => Ok(()),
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
                    GlobalData::Bytes(_) => None,
                };
                match target_ty {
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
                        Some(
                            Type::Void
                                | Type::CChar
                                | Type::CSChar
                                | Type::CUChar
                                | Type::I8
                        )
                    ) =>
                    {
                        Ok(())
                    }
                    _ => Err("has an incompatible global address initializer".into()),
                }
            }
            GlobalItem::Aggregate(items) => match expected {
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
                        if field.bit_width.is_some() && !matches!(item, GlobalItem::Zero) {
                            return Err(format!(
                                "cannot statically initialize bit-field `{}`",
                                field.name
                            ));
                        }
                        if matches!(self.types.get(field.ty), Some(Type::Array { length: 0, .. }))
                            && !matches!(item, GlobalItem::Zero)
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

    fn contains_flexible_array(&self, id: usize) -> bool {
        let Some(Type::Struct { fields, .. }) = self.types.get(id) else {
            return false;
        };
        fields.iter().any(|field| match self.types.get(field.ty) {
            Some(Type::Array { length: 0, .. }) => true,
            Some(Type::Array { element, .. }) => self.contains_flexible_array(*element),
            Some(Type::Struct { .. }) => self.contains_flexible_array(field.ty),
            _ => false,
        })
    }

    /// Whether an aggregate occupies at least one byte. Only zero-width
    /// bit-fields and zero-length arrays are storage-less, so this matches the
    /// layout engine without needing a target data model.
    fn type_has_storage(&self, id: usize) -> bool {
        match self.types.get(id) {
            Some(Type::Struct { fields, .. }) => fields.iter().any(|field| {
                field.bit_width != Some(0) && self.type_has_storage(field.ty)
            }),
            Some(Type::Array { element, length }) => {
                *length > 0 && self.type_has_storage(*element)
            }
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
        errors: &mut Vec<VerifyError>,
    ) {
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
            } else if self.types[*parameter] == Type::VaList {
                errors.push(VerifyError {
                    function: None,
                    block: None,
                    message: format!("signature {owner} cannot take va_list storage by value"),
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
                if let Some(message) = self
                    .by_value_aggregate_error(&format!("function {function_id} signature"), *id)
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
        let mut errors = Vec::new();
        self.verify_types(&mut errors);
        self.verify_function_aggregate_signatures(&mut errors);
        self.verify_origins(&mut errors);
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
            if let Some(symbol) = &function.external {
                // `c` is a plain C function symbol; `method` is a Tuzo method
                // implementation exported from another module. Method symbols
                // carry the by-value `SEL` (a struct) argument that plain C
                // declarations never spell, so the two domains admit different
                // parameter shapes.
                let c_domain = symbol.domain == "c";
                let method_domain = symbol.domain == "method";
                let supported = |ty: &Type| {
                    matches!(
                        ty,
                        Type::I32 | Type::Pointer(_) | Type::Block(_) | Type::Function(_)
                    )
                        || (c_domain
                            && (ty.is_c_integer()
                                || matches!(
                                    ty,
                                    Type::CFloat
                                        | Type::CDouble
                                        | Type::CLongDouble
                                        | Type::Struct { .. }
                                )))
                        || (method_domain && matches!(ty, Type::I8 | Type::Bool | Type::Struct { .. }))
                };
                let result_supported = match self.types[function.signature.result] {
                    Type::I32 | Type::Void | Type::Pointer(_) => true,
                    Type::I8 | Type::Bool => method_domain,
                    ref ty if c_domain => {
                        ty.is_c_integer()
                            || matches!(
                                ty,
                                Type::CFloat
                                    | Type::CDouble
                                    | Type::CLongDouble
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
                            && value.kind
                                == (ValueKind::Parameter {
                                    function: function_id,
                                    index,
                                }) => {}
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
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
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
                    ValueKind::Parameter { function, index } => {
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
                Some(Terminator::Jump { args, .. }) => {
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
                        message:
                            "cmp.eq requires matching i32, bool, pointer or function operands".into(),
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
                    Some(value) if value < 0
                        && self.types.get(*ty).is_some_and(Type::is_unsigned_integer_kind) =>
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
                if !is_finite_decimal_float(value) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: format!("float.const value `{value}` is not a finite decimal"),
                    });
                }
                self.check_result(function_id, block_id, *result, *ty, errors);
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
                if !self
                    .types
                    .get(selected)
                    .is_some_and(Type::is_integer)
                {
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
                                message: format!("{} operands must have the same type", op.opcode()),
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
                    if op.is_signed_order()
                        && ty.and_then(Type::signed_integer) != Some(true)
                    {
                        errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!(
                                "{} requires a signed integer type with known signedness",
                                op.opcode()
                            ),
                        });
                    }
                    if op.is_unsigned_order()
                        && ty.and_then(Type::signed_integer) != Some(false)
                    {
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
                result,
                value,
                ty,
                ..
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
                if !source_float
                    || !self
                        .types
                        .get(*target)
                        .is_some_and(Type::is_integer)
                {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "fp.to_int requires floating source and integer target".into(),
                    });
                }
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::FloatToBool {
                result, value, ..
            } => {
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
                let sized = self
                    .types
                    .get(*source)
                    .is_some_and(|ty| ty.is_integer() || ty.is_float() || *ty == Type::Bool || matches!(ty, Type::Pointer(_) | Type::Struct { .. }));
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
            Instruction::Alloca {
                result, element, ..
            } => {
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
                self.check_result(function_id, block_id, *result, *element, errors);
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
            Instruction::GlobalAddress {
                result, global, ..
            } => {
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
                    Some(Global { data: GlobalData::Symbol(symbol), .. }) => self
                        .types
                        .iter()
                        .position(|ty| *ty == Type::Pointer(symbol.ty)),
                    Some(Global { data: GlobalData::Extern(symbol), .. }) => self
                        .types
                        .iter()
                        .position(|ty| *ty == Type::Pointer(symbol.ty)),
                    _ => c_char
                        .into_iter()
                        .chain(bytes)
                        .find_map(|element| {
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
                result, base, field, ..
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
                    Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_))
                ) {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "null.ptr requires a pointer, function or block type".into(),
                    });
                    return;
                }
                self.check_result(function_id, block_id, *result, *pointer, errors);
            }
            Instruction::PtrCast {
                result,
                value,
                target,
                ..
            } => {
                let castable = |ty: Option<&Type>| {
                    matches!(ty, Some(Type::Pointer(_) | Type::Function(_) | Type::Block(_)))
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
                self.check_result(function_id, block_id, *result, *target, errors);
            }
            Instruction::PtrOffset {
                result, base, index, ..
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
                check_operand(index, self.i32_type(), errors);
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
            Instruction::VaStart { list, .. } | Instruction::VaEnd { list, .. } => {
                self.verify_va_list_value(function_id, block_id, *list, errors);
                if matches!(instruction, Instruction::VaStart { .. })
                    && !self.functions[function_id].signature.variadic
                {
                    errors.push(VerifyError { function: Some(function_id), block: Some(block_id), message: "va.start requires a variadic function definition".into() });
                }
            }
            Instruction::VaCopy { dst, src, .. } => {
                self.verify_va_list_value(function_id, block_id, *dst, errors);
                self.verify_va_list_value(function_id, block_id, *src, errors);
            }
            Instruction::VaArg { result, list, .. } => {
                self.verify_va_list_value(function_id, block_id, *list, errors);
                let ty = self.values.get(*result).map(|value| value.ty);
                let supported = ty.and_then(|ty| self.types.get(ty)).is_some_and(|ty| ty.is_integer() || ty.is_float() || matches!(ty, Type::Bool | Type::Pointer(_)));
                if !supported {
                    errors.push(VerifyError { function: Some(function_id), block: Some(block_id), message: "va.arg currently supports scalar integer, floating, and pointer types only".into() });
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
                if signature.variadic {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "variadic indirect calls are outside the tuir 0.3 slice".into(),
                    });
                    return;
                }
                if args.len() != signature.params.len() {
                    errors.push(VerifyError {
                        function: Some(function_id),
                        block: Some(block_id),
                        message: "indirect call argument count does not match signature".into(),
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
                for (index, arg) in args.iter().enumerate().skip(fixed) {
                    match self.operand_type(arg) {
                        Some(ty) if self.is_default_promoted(ty) => {}
                        _ => errors.push(VerifyError {
                            function: Some(function_id),
                            block: Some(block_id),
                            message: format!(
                                "variadic argument {index} is not in its default-promoted form"
                            ),
                        }),
                    }
                }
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
            errors.push(VerifyError { function: Some(function), block: Some(block), message: "va_list instruction requires a value pointing to va_list storage".into() });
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
                message: format!(
                    "bit-field offset {bit_offset} is outside its byte storage unit"
                ),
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
            Some(ty @ (Type::Void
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
            | Type::CLongDouble)) => ty.text_name().into(),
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
            Some(Type::Array { element, length }) => {
                format!("{}[{length}]", self.type_name(*element))
            }
            Some(Type::VaList) => "va_list".into(),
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

    /// C default argument promotions (C17 6.5.2.2p6) are performed by the
    /// builder; the verifier only accepts extra variadic operands that are
    /// already in their promoted form.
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
                    | Type::CDouble
                    | Type::CLongDouble
                    | Type::Pointer(_)
                    | Type::Function(_)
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
                result,
                ty,
                value,
                ..
            } => format!(
                "%{result} = int.const {} {value}",
                self.type_name(*ty)
            ),
            Instruction::FloatConst {
                result,
                ty,
                value,
                ..
            } => format!(
                "%{result} = float.const {} {value}",
                self.type_name(*ty)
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
                result,
                value,
                ty,
                ..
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
            Instruction::FloatToBool {
                result, value, ..
            } => format!("%{result} = fp.to_bool {}", self.dump_operand(value)),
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
                result, address, ..
            } => format!("%{} = load {}", result, self.dump_operand(address)),
            Instruction::Store { address, value, .. } => format!(
                "store {}, {}",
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
            Instruction::PtrCast {
                result, value, ..
            } => format!("%{result} = ptr.cast {}", self.dump_operand(value)),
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
                result,
                function,
                ..
            } => format!("%{result} = fn.address @f{function}"),
            Instruction::VaStart { list, .. } => format!("va.start %v{list}"),
            Instruction::VaArg { result, list, .. } => format!("%{result} = va.arg %v{list}"),
            Instruction::VaCopy { dst, src, .. } => format!("va.copy %v{dst}, %v{src}"),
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

fn instruction_origin(instruction: &Instruction) -> Option<&SourceOrigin> {
    match instruction {
        Instruction::IntConvert { origin, .. }
        | Instruction::IntConst { origin, .. }
        | Instruction::FloatConst { origin, .. }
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
        | Instruction::Load { origin, .. }
        | Instruction::Store { origin, .. }
        | Instruction::BitfieldLoad { origin, .. }
        | Instruction::BitfieldStore { origin, .. }
        | Instruction::GlobalAddress { origin, .. }
        | Instruction::FieldAddress { origin, .. }
        | Instruction::ArrayDecay { origin, .. }
        | Instruction::NullPointer { origin, .. }
        | Instruction::PtrCast { origin, .. }
        | Instruction::PtrOffset { origin, .. }
        | Instruction::Call { origin, .. }
        | Instruction::CallBlock { origin, .. }
        | Instruction::FnAddress { origin, .. }
        | Instruction::CallIndirect { origin, .. }
        | Instruction::VaStart { origin, .. }
        | Instruction::VaArg { origin, .. }
        | Instruction::VaCopy { origin, .. }
        | Instruction::VaEnd { origin, .. } => origin.as_ref(),
    }
}

fn instruction_value_operands(instruction: &Instruction) -> Vec<&ValueId> {
    match instruction {
        Instruction::VaStart { list, .. } | Instruction::VaArg { list, .. } | Instruction::VaEnd { list, .. } => vec![list],
        Instruction::VaCopy { dst, src, .. } => vec![dst, src],
        _ => Vec::new(),
    }
}

fn instruction_operands(instruction: &Instruction) -> Vec<&Operand> {
    match instruction {
        Instruction::IntConst { .. } | Instruction::FloatConst { .. } => Vec::new(),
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
        Instruction::Alloca { .. } => Vec::new(),
        Instruction::SizeOf { .. } | Instruction::AlignOf { .. } => Vec::new(),
        Instruction::Load { address, .. } => vec![address],
        Instruction::Store { address, value, .. } => vec![address, value],
        Instruction::BitfieldLoad { address, .. } => vec![address],
        Instruction::BitfieldStore { address, value, .. } => vec![address, value],
        Instruction::GlobalAddress { .. } => Vec::new(),
        Instruction::FieldAddress { base, .. } => vec![base],
        Instruction::ArrayDecay { address, .. } => vec![address],
        Instruction::NullPointer { .. } => Vec::new(),
        Instruction::PtrCast { value, .. } => vec![value],
        Instruction::PtrOffset { base, index, .. } => vec![base, index],
        Instruction::Call { args, .. } => args.iter().collect(),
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
        | Instruction::IntConvert { result, .. }
        | Instruction::IntConst { result, .. }
        | Instruction::FloatConst { result, .. }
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
        | Instruction::PtrCast { result, .. }
        | Instruction::PtrOffset { result, .. }
        | Instruction::FnAddress { result, .. } => vec![*result],
        Instruction::Store { .. } => Vec::new(),
        Instruction::BitfieldStore { .. } => Vec::new(),
        Instruction::VaArg { result, .. } => vec![*result],
        Instruction::VaStart { .. } | Instruction::VaCopy { .. } | Instruction::VaEnd { .. } => {
            Vec::new()
        },
        Instruction::Call { result, .. }
        | Instruction::CallBlock { result, .. }
        | Instruction::CallIndirect { result, .. } => result.iter().copied().collect(),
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
                kind: ValueKind::Parameter { function: 0, index },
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
            messages.iter().any(|message| message.contains("no storage")),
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
            assert!(messages.iter().any(|message| message.contains(
                if invalid == 1 {
                    "missing global"
                } else {
                    "interned pointer type of the global"
                }
            )));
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
                0 => (c_char, vec![GlobalItem::I32(300)], "outside the 8-bit range"),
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
            name: "Recursive".into(),
            is_union: false,
            packed: false,
            align: None,
            fields: vec![StructField {
                name: "next".into(),
                ty: 1,
                bit_width: None,
                align: None,
            }],
        });
        forward.add_type(Type::I32);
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
            (unnamed_field, "anonymous member 0 must be a struct or union"),
            (forward, "must reference an earlier type"),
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
            (null_of_int, "null.ptr requires a pointer, function or block type"),
            (null_result, "expected"),
            (cast_of_int, "ptr.cast requires pointer, function or block operands"),
            (cast_to_int, "ptr.cast requires pointer, function or block operands"),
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
                result: loaded,
                address: Operand::Value(0),
                origin: None,
            });
        let mut void_store = pointer_module();
        void_store.functions[0].blocks[0]
            .instructions
            .push(Instruction::Store {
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
            variadic: false,
        }));
        let callee = module.add_value(Value {
            ty: block_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 0,
            },
            origin: None,
        });
        let argument = module.add_value(Value {
            ty: i32_ty,
            kind: ValueKind::Parameter {
                function: 0,
                index: 1,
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

use std::fmt::Display;

pub struct Message {
    pub(crate) english: String,
    pub(crate) chinese: Option<String>,
}

impl Message {
    pub fn english(&self) -> &str {
        &self.english
    }

    pub fn append(&mut self, suffix: &Self) {
        self.english.push_str(&suffix.english);
        if let Some(chinese) = &mut self.chinese {
            chinese.push_str(suffix.chinese.as_deref().unwrap_or(&suffix.english));
        }
    }

    pub fn into_parts(self) -> (String, Option<String>) {
        (self.english, self.chinese)
    }
}

impl From<String> for Message {
    fn from(english: String) -> Self {
        Self { english, chinese: None }
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self { english: text.into(), chinese: None }
    }
}

impl From<&String> for Message {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}

type Translations = [&'static str; 2];

pub fn format_message(mut template: &str, arguments: &[(&str, &dyn Display)]) -> String {
    use std::fmt::Write;

    let mut message = String::with_capacity(template.len());
    while let Some((prefix, placeholder)) = template.split_once('{') {
        let Some((name, rest)) = placeholder.split_once('}') else {
            break;
        };
        message.push_str(prefix);
        if let Some((_, value)) = arguments.iter().find(|(key, _)| *key == name) {
            write!(message, "{value}").expect("formatting a diagnostic message failed");
        } else {
            message.push('{');
            message.push_str(name);
            message.push('}');
        }
        template = rest;
    }
    message.push_str(template);
    message
}

macro_rules! messages {
    ($($table:ident => $name:ident($($arg:ident),*) = [$english:literal, $chinese:literal];)+) => {
        $(
            const $table: Translations = [$english, $chinese];

            pub fn $name($($arg: impl Display),*) -> Message {
                Message {
                    english: format_message($table[0], &[$((stringify!($arg), &$arg)),*]),
                    chinese: Some(format_message($table[1], &[$((stringify!($arg), &$arg)),*])),
                }
            }
        )+
    };
}

messages! {
    BLOCK_ARGUMENT_TYPE => block_argument_type(index, actual, expected) = [
        "argument {index} to block call has incompatible type '{actual}', expected '{expected}'",
        "Block 调用的第 {index} 个实参类型不兼容：当前类型为 '{actual}'，预期类型为 '{expected}'"
    ];
    INIT_OBJECT_TYPE => init_object_type(target, source) = [
        "initializing '{target}' from expression of incompatible object type '{source}'",
        "无法用类型为 '{source}' 的对象表达式初始化 '{target}'，对象类型不兼容"
    ];
    CAST_FROM_SMALLER_INTEGER => cast_from_smaller_integer(target, source) = [
        "cast to '{target}' from smaller integer type '{source}'",
        "将位宽较小的整数类型 '{source}' 强制转换为 '{target}'"
    ];
    CAST_TO_SMALLER_INTEGER => cast_to_smaller_integer(target, source) = [
        "cast to smaller integer type '{target}' from '{source}'",
        "将 '{source}' 强制转换为位宽较小的整数类型 '{target}'"
    ];
    INIT_FROM_NULLPTR => init_from_nullptr(target) = [
        "initializing '{target}' with an expression of incompatible type 'nullptr_t'",
        "无法用不兼容的 'nullptr_t' 表达式初始化 '{target}'"
    ];
    INIT_POINTER_FROM_SCALAR => init_pointer_from_scalar(target, source) = [
        "initializing '{target}' from scalar expression of type '{source}' — pointer/object expected",
        "初始化 '{target}' 需要指针或对象，但提供了类型为 '{source}' 的标量表达式"
    ];
    INIT_SCALAR_FROM_POINTER => init_scalar_from_pointer(target, source) = [
        "initializing '{target}' from pointer/object expression of type '{source}' — scalar expected",
        "初始化 '{target}' 需要标量，但提供了类型为 '{source}' 的指针或对象表达式"
    ];
    BLOCK_MIN_ARGUMENTS => block_min_arguments(expected, actual) = [
        "too few arguments to block call, expected at least {expected}, have {actual}",
        "Block 调用的实参过少：至少需要 {expected} 个，实际有 {actual} 个"
    ];
    BLOCK_ARGUMENT_COUNT => block_argument_count(expected, actual) = [
        "block call expects {expected} arguments, have {actual}",
        "Block 调用需要 {expected} 个实参，实际有 {actual} 个"
    ];
    PASS_INCOMPATIBLE_NULLPTR => pass_incompatible_nullptr(target) = [
        "passing 'nullptr_t' to parameter of incompatible type '{target}'",
        "无法将 'nullptr_t' 传给类型不兼容的形参 '{target}'"
    ];
    EXPECTED_EXPRESSION => expected_expression() = ["expected expression", "此处需要表达式"];
    EXPECTED_IDENTIFIER => expected_identifier() = ["expected identifier", "此处需要标识符"];
    EXPECTED_TOKEN => expected_token(token) = ["expected {token}", "此处应为 {token}"];
    EXPECTED_EXPRESSION_SEMICOLON => expected_expression_semicolon() = [
        "expected ';' after expression", "表达式后缺少 ';'"
    ];
    EXPECTED_RETURN_SEMICOLON => expected_return_semicolon() = [
        "expected ';' after return statement", "return 语句后缺少 ';'"
    ];
    EXPECTED_ASM_SEMICOLON => expected_asm_semicolon() = [
        "expected ';' after asm", "asm 语句后缺少 ';'"
    ];
    EXPECTED_BREAK_SEMICOLON => expected_break_semicolon() = [
        "expected ';' after break", "break 语句后缺少 ';'"
    ];
    EXPECTED_CONTINUE_SEMICOLON => expected_continue_semicolon() = [
        "expected ';' after continue", "continue 语句后缺少 ';'"
    ];
    EXPECTED_GOTO_SEMICOLON => expected_goto_semicolon() = [
        "expected ';' after goto", "goto 语句后缺少 ';'"
    ];
    EXPECTED_THROW_SEMICOLON => expected_throw_semicolon() = [
        "expected ';' after @throw", "@throw 语句后缺少 ';'"
    ];
    EXPECTED_DO_WHILE_SEMICOLON => expected_do_while_semicolon() = [
        "expected ';' after do/while statement", "do/while 语句后缺少 ';'"
    ];
    EXPECTED_FOR_CONDITION_SEMICOLON => expected_for_condition_semicolon() = [
        "expected ';' after for condition", "for 循环的条件后缺少 ';'"
    ];
    EXPECTED_FUNCTION_SEMICOLON => expected_function_semicolon() = [
        "expected ';' after function decl", "函数声明后缺少 ';'"
    ];
    EXPECTED_STATIC_ASSERT_SEMICOLON => expected_static_assert_semicolon() = [
        "expected ';' after '_Static_assert'", "静态断言后缺少 ';'"
    ];
    EXPECTED_TOP_LEVEL_SEMICOLON => expected_top_level_semicolon() = [
        "expected ';' after top level declarator", "顶层声明符后缺少 ';'"
    ];
    EXPECTED_STRUCT_SEMICOLON => expected_struct_semicolon() = [
        "expected ';' after struct", "结构体声明后缺少 ';'"
    ];
    EXPECTED_FIELD_SEMICOLON => expected_field_semicolon() = [
        "expected ';' after field", "字段声明后缺少 ';'"
    ];
    EXPECTED_ENUM_SEMICOLON => expected_enum_semicolon() = [
        "expected ';' after enum", "枚举声明后缺少 ';'"
    ];
    EXPECTED_PROPERTY_DIRECTIVE_SEMICOLON => expected_property_directive_semicolon() = [
        "expected ';' after @synthesize/@dynamic", "@synthesize 或 @dynamic 指令后缺少 ';'"
    ];
    EXPECTED_IVAR_SEMICOLON => expected_ivar_semicolon() = [
        "expected ';' after ivar", "实例变量声明后缺少 ';'"
    ];
    EXPECTED_METHOD_SEMICOLON => expected_method_semicolon() = [
        "expected ';' after method declaration", "方法声明后缺少 ';'"
    ];
    EXPECTED_CLASS_SEMICOLON => expected_class_semicolon() = [
        "expected ';' after @class", "@class 声明后缺少 ';'"
    ];
    EXPECTED_MODULE_SEMICOLON => expected_module_semicolon() = [
        "expected ';' after module directive", "模块指令后缺少 ';'"
    ];
    EXPECTED_USING_NAMESPACE_SEMICOLON => expected_using_namespace_semicolon() = [
        "expected ';' after @using namespace", "@using namespace 指令后缺少 ';'"
    ];
    EXPECTED_USING_SEMICOLON => expected_using_semicolon() = [
        "expected ';' after @using", "@using 指令后缺少 ';'"
    ];
    EXPECTED_DECLARATION_SEMICOLON => expected_declaration_semicolon() = [
        "expected ';' at end of declaration", "声明末尾缺少 ';'"
    ];
    EXPECTED_DECLARATION_LIST_SEMICOLON => expected_declaration_list_semicolon() = [
        "expected ';' at end of declaration list", "声明列表末尾缺少 ';'"
    ];
    EXPECTED_ASSIGN => expected_assign() = [
        "expected '='", "此处应为 '='"
    ];
    EXPECTED_TYPEOF_OPEN => expected_typeof_open() = [
        "expected '(' after 'typeof'", "'typeof' 后缺少 '('"
    ];
    EXPECTED_TYPEOF_CLOSE => expected_typeof_close() = [
        "expected ')' after typeof operand", "typeof 操作数后缺少 ')'"
    ];
    EXPECTED_ATOMIC_OPEN => expected_atomic_open() = [
        "expected '(' after '_Atomic'", "'_Atomic' 后缺少 '('"
    ];
    EXPECTED_ATOMIC_CLOSE => expected_atomic_close() = [
        "expected ')' after '_Atomic' type", "'_Atomic' 的类型后缺少 ')'"
    ];
    EXPECTED_BITINT_OPEN => expected_bitint_open() = [
        "expected '(' after '_BitInt'", "'_BitInt' 后缺少 '('"
    ];
    EXPECTED_BITINT_CLOSE => expected_bitint_close() = [
        "expected ')' after the '_BitInt' width", "'_BitInt' 的位宽后缺少 ')'"
    ];
    EXPECTED_SELECTOR_OPEN => expected_selector_open() = [
        "expected '(' after '@selector'", "'@selector' 后缺少 '('"
    ];
    EXPECTED_PROTOCOL_OPEN => expected_protocol_open() = [
        "expected '(' after '@protocol'", "'@protocol' 后缺少 '('"
    ];
    EXPECTED_ENCODE_OPEN => expected_encode_open() = [
        "expected '(' after '@encode'", "'@encode' 后缺少 '('"
    ];
    EXPECTED_GENERIC_OPEN => expected_generic_open() = [
        "expected '(' after '_Generic'", "'_Generic' 后缺少 '('"
    ];
    EXPECTED_GENERIC_COMMA => expected_generic_comma() = [
        "expected ',' in generic selection", "泛型选择中缺少 ','"
    ];
    EXPECTED_GENERIC_COLON => expected_generic_colon() = [
        "expected ':' in generic association", "泛型关联项中缺少 ':'"
    ];
    EXPECTED_GENERIC_CLOSE => expected_generic_close() = [
        "expected ')' after generic selection", "泛型选择末尾缺少 ')'"
    ];
    EXPECTED_IF_OPEN => expected_if_open() = [
        "expected '(' after 'if'", "'if' 后缺少 '('"
    ];
    EXPECTED_WHILE_OPEN => expected_while_open() = [
        "expected '(' after 'while'", "'while' 后缺少 '('"
    ];
    EXPECTED_FOR_OPEN => expected_for_open() = [
        "expected '(' after 'for'", "'for' 后缺少 '('"
    ];
    EXPECTED_SWITCH_OPEN => expected_switch_open() = [
        "expected '(' after 'switch'", "'switch' 后缺少 '('"
    ];
    EXPECTED_LOOP_VARIABLE => expected_loop_variable() = [
        "expected loop variable name in for-in", "for-in 循环缺少循环变量名"
    ];
    EXPECTED_LOOP_IN => expected_loop_in() = [
        "expected 'in' after loop variable", "循环变量后缺少 'in'"
    ];
    EXPECTED_RANGE_CLOSE => expected_range_close() = [
        "expected ')' after range bounds", "区间边界后缺少 ')'"
    ];
    EXPECTED_INTERFACE_NAME => expected_interface_name() = [
        "expected class name after @interface", "@interface 后缺少类名"
    ];
    EXPECTED_IMPLEMENTATION_NAME => expected_implementation_name() = [
        "expected class name after @implementation", "@implementation 后缺少类名"
    ];
    EXPECTED_PROTOCOL_NAME => expected_protocol_name() = [
        "expected protocol name", "此处需要协议名"
    ];
    EXPECTED_MODULE_NAME => expected_module_name() = [
        "expected a module name after directive", "指令后缺少模块名"
    ];
    EXPECTED_MODULE_COMPONENT => expected_module_component() = [
        "expected an identifier after '.' in module name", "模块名中的 '.' 后缺少标识符"
    ];
    EXPECTED_NAMESPACE_NAME => expected_namespace_name() = [
        "expected namespace name", "此处需要命名空间名"
    ];
    EXPECTED_NAMESPACE_END => expected_namespace_end() = [
        "expected '@endns' to close namespace", "命名空间末尾缺少 '@endns'"
    ];
    MATCH_OPENER => match_opener(token) = ["to match this {token}", "与此处的 {token} 匹配"];
    CANNOT_FIND_CLASS => cannot_find_class(name) = [
        "cannot find class '{name}' for @implementation",
        "找不到与 @implementation 对应的类 '{name}'"
    ];
    AMBIGUOUS_IMPORT => ambiguous_import(name, first, second) = [
        "ambiguous import: '{name}' imported from both '{first}' and '{second}'",
        "导入名称 '{name}' 存在歧义：它同时来自 '{first}' 和 '{second}'"
    ];
    NAME_CONFLICT => name_conflict(name) = [
        "'{name}' conflicts with an existing symbol",
        "'{name}' 与已有符号冲突"
    ];
    OWNED_CLASS_MISSING => owned_class_missing(name) = [
        "owned class `{name}` has no declaration in this unit",
        "本编译单元没有类 `{name}` 的声明，但包含它的实现"
    ];
    TUIR_QUALIFIED_FUNCTION => tuir_qualified_function(name) = [
        "qualified module functions require TUIR LLVM: `{name}`",
        "带限定名的模块函数需要 TUIR LLVM 后端：`{name}`"
    ];
    TUIR_ARC_RETURN_TYPE => tuir_arc_return_type() = [
        "ARC return attributes require a Tuzo object pointer result",
        "ARC 返回值属性要求函数返回 Tuzo 对象指针"
    ];
    TUIR_ARC_RETURN_CONFLICT => tuir_arc_return_conflict(name) = [
        "conflicting ARC return conventions for `{name}`",
        "函数 `{name}` 的 ARC 返回值约定相互冲突"
    ];
    TUIR_LINKAGE_CONFLICT => tuir_linkage_conflict(name) = [
        "conflicting linkage for TUIR function `{name}`",
        "TUIR 函数 `{name}` 的链接属性相互冲突"
    ];
    TUIR_SIGNATURE_CONFLICT => tuir_signature_conflict(name) = [
        "conflicting TUIR function signature `{name}`",
        "TUIR 函数 `{name}` 的签名相互冲突"
    ];
    TUIR_DUPLICATE_FUNCTION => tuir_duplicate_function(name) = [
        "duplicate TUIR function definition `{name}`",
        "TUIR 函数 `{name}` 重复定义"
    ];
    TUIR_FUNCTION_ATTRIBUTE => tuir_function_attribute(name, attribute) = [
        "function `{name}` carries attribute {attribute}, which is outside the TUIR C5 capability fence",
        "TUIR C5 不支持函数 `{name}` 上的属性 {attribute}"
    ];
    TUIR_FUNCTION_EFFECTS => tuir_function_effects() = [
        "function effects are outside the TUIR slice", "TUIR 暂不支持此处的函数效应声明"
    ];
    TUIR_PARAMETER_ATTRIBUTES => tuir_parameter_attributes() = [
        "parameter attributes are outside the TUIR slice", "TUIR 暂不支持此处的参数属性"
    ];
    TUIR_HEADER_STATIC_CONTEXT => tuir_header_static_context(name, file, line, column) = [
        " (in static function `{name}` referenced at {file}:{line}:{column})",
        "（位于静态函数 `{name}` 中，引用位置 {file}:{line}:{column}）"
    ];
}

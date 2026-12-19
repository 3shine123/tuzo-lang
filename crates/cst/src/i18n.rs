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
        Self {
            english,
            chinese: None,
        }
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self {
            english: text.into(),
            chinese: None,
        }
    }
}

impl From<&String> for Message {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}

type Translations = [&'static str; 2];

const fn template_matches_arguments<const N: usize>(template: &str, arguments: [&str; N]) -> bool {
    let mut seen = [false; N];
    let mut rest = template.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte != b'{' && byte != b'}' {
            continue;
        }
        if let Some((&next, tail)) = rest.split_first() {
            if next == byte {
                rest = tail;
                continue;
            }
        }
        if byte == b'}' {
            return false;
        }

        let mut end = 0;
        while end < rest.len() && rest[end] != b'}' {
            end += 1;
        }
        if end == 0 || end == rest.len() {
            return false;
        }
        let (name, tail) = rest.split_at(end);
        let mut index = 0;
        while index < N && !same_bytes(name, arguments[index].as_bytes()) {
            index += 1;
        }
        if index == N {
            return false;
        }
        seen[index] = true;
        rest = tail.split_at(1).1;
    }

    let mut index = 0;
    while index < N {
        if !seen[index] {
            return false;
        }
        index += 1;
    }
    true
}

const fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub fn format_message(mut template: &str, arguments: &[(&str, &dyn Display)]) -> String {
    use std::fmt::Write;

    let mut message = String::with_capacity(template.len());
    while let Some(index) = template.find(['{', '}']) {
        let (prefix, brace) = template.split_at(index);
        message.push_str(prefix);
        match brace.as_bytes() {
            [b'{', b'{', ..] | [b'}', b'}', ..] => {
                message.push(brace.as_bytes()[0] as char);
                template = &brace[2..];
            }
            [b'}', ..] => {
                message.push('}');
                template = &brace[1..];
            }
            _ => {
                let Some((name, rest)) = brace[1..].split_once('}') else {
                    template = brace;
                    break;
                };
                if let Some((_, value)) = arguments.iter().find(|(key, _)| *key == name) {
                    write!(message, "{value}").expect("formatting a diagnostic message failed");
                } else {
                    message.push('{');
                    message.push_str(name);
                    message.push('}');
                }
                template = rest;
            }
        }
    }
    message.push_str(template);
    message
}

macro_rules! messages {
    ($($table:ident => $name:ident($($arg:ident),*) = [$english:literal, $chinese:literal];)+) => {
        $(
            const $table: Translations = [$english, $chinese];
            const _: () = {
                let arguments = [$(stringify!($arg)),*];
                assert!(
                    template_matches_arguments($table[0], arguments),
                    concat!(stringify!($table), ": invalid English template placeholders")
                );
                assert!(
                    template_matches_arguments($table[1], arguments),
                    concat!(stringify!($table), ": invalid Chinese template placeholders")
                );
            };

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
    VALUE_METHOD_POINTER_RECEIVER => value_method_pointer_receiver(selector, tag, pointer_type) = [
        "'{selector}' is a value method on '{tag}', but the receiver has type '{pointer_type}'; explicitly dereference the receiver as in '[*ptr selector]'",
        "'{selector}' 是 '{tag}' 上的值方法，但接收者的类型为 '{pointer_type}'；请像 '[*ptr selector]' 这样显式解引用接收者"
    ];
    DISTINCT_POINTER_COMPARISON => distinct_pointer_comparison(lhs, rhs) = [
        "comparison of distinct pointer types ('{lhs}' and '{rhs}') [-Wcompare-distinct-pointer-types]",
        "\u{6bd4}\u{8f83}\u{4e0d}\u{540c}\u{7684}\u{6307}\u{9488}\u{7c7b}\u{578b} ('{lhs}' \u{548c} '{rhs}') [-Wcompare-distinct-pointer-types]"
    ];
    TUIR_UNKNOWN_CLASS => tuir_unknown_class(name) = [
        "unknown class `{name}`", "未知的类 `{name}`"
    ];
    TUIR_STRUCT_MISSING_FIELD => tuir_struct_missing_field(name) = [
        "struct has no field `{name}`", "结构体没有字段 `{name}`"
    ];
    TUIR_DUPLICATE_LABEL => tuir_duplicate_label(name) = [
        "duplicate label `{name}`", "标签 `{name}` 重复定义"
    ];
    TUIR_UNDEFINED_GOTO_LABEL => tuir_undefined_goto_label(name) = [
        "goto to undefined label `{name}`", "goto 引用了未定义的标签 `{name}`"
    ];
    TUIR_UNKNOWN_LOCAL => tuir_unknown_local(name) = [
        "unknown local `{name}`", "未知的局部变量 `{name}`"
    ];
    TUIR_UNKNOWN_VALUE => tuir_unknown_value(name) = [
        "unknown TUIR value `{name}`", "未知的 TUIR 值 `{name}`"
    ];
    TUIR_MINIMUM_ALIGNMENT => tuir_minimum_alignment(natural) = [
        "requested alignment is less than minimum alignment of {natural} for the declared type", "请求的对齐量小于声明类型的最小对齐量 {natural}"
    ];
    TUIR_FILE_SCOPE_OBJECT_NAME => tuir_file_scope_object_name() = [
        "file-scope object requires a name", "文件作用域中的对象需要名称"
    ];
    TUIR_LOCAL_NAME => tuir_local_name() = [
        "local variable requires a name", "局部变量需要名称"
    ];
    TUIR_IVAR_NAME => tuir_ivar_name() = [
        "ivar access requires an ivar name", "访问实例变量时需要指定变量名"
    ];
    TUIR_INITIALIZER_STRING_LENGTH => tuir_initializer_string_length() = [
        "initializer-string is too long for the array", "初始化字符串超出了数组容量"
    ];
    TUIR_NONFINITE_FLOAT_INITIALIZER => tuir_nonfinite_float_initializer() = [
        "floating initializer is not finite", "浮点初始化值必须为有限数"
    ];
    TUIR_NONFINITE_FLOAT_CONSTANT => tuir_nonfinite_float_constant() = [
        "floating constant is not finite", "浮点常量必须为有限数"
    ];
    TUIR_CONSTEXPR_INITIALIZER_TYPE => tuir_constexpr_initializer_type() = [
        "constexpr initializer is not exactly representable in the declared type or has an incompatible type", "constexpr 初始化值无法用声明的类型精确表示，或初始化器类型不兼容"
    ];
    TUIR_CONSTEXPR_AGGREGATE_INITIALIZER => tuir_constexpr_aggregate_initializer() = [
        "constexpr aggregate initializer requires braces or a compatible aggregate constant expression", "constexpr 聚合类型需要花括号初始化列表或类型兼容的聚合常量表达式"
    ];
    TUIR_CONSTEXPR_BIT_FIELD_WIDTH => tuir_constexpr_bit_field_width() = [
        "constexpr bit-field initializer requires a width from 1 through 64", "constexpr 位域初始化要求位宽在 1 到 64 之间"
    ];
    TUIR_BIT_FIELD_LAYOUT => tuir_bit_field_layout() = [
        "bit-field layout entry is missing", "缺少位域的布局信息"
    ];
    TUIR_INVALID_BIT_FIELD_INITIALIZER => tuir_invalid_bit_field_initializer() = [
        "invalid bit-field initializer", "无效的位域初始化器"
    ];
    TUIR_INCOMPLETE_UNION_LAYOUT => tuir_incomplete_union_layout() = [
        "union object has no complete layout", "联合体对象缺少完整的布局信息"
    ];
    TUIR_POSITIVE_ARRAY_LENGTH => tuir_positive_array_length() = [
        "array length must be positive", "数组长度必须为正数"
    ];
    TUIR_CONTINUE_OUTSIDE_LOOP => tuir_continue_outside_loop() = [
        "`continue` is not inside a loop", "`continue` 必须位于循环内"
    ];
    TUIR_EXPR_NOT_LVALUE => tuir_expr_not_lvalue() = [
        "expression is not a TUIR lvalue", "该表达式无法作为 TUIR 左值使用"
    ];
    TUIR_SUBSCRIPT_POINTER_OPERAND => tuir_subscript_pointer_operand() = [
        "subscript requires a pointer operand", "下标运算需要指针操作数"
    ];
    TUIR_ARRAY_DECAY_TYPE => tuir_array_decay_type() = [
        "array decay requires an array type", "数组到指针的隐式转换需要数组类型"
    ];
    TUIR_DIVISION_SIGNEDNESS => tuir_division_signedness() = [
        "division requires a known signedness", "除法运算要求类型的有符号性已知"
    ];
    TUIR_ENUM_UNDERLYING_INTEGER => tuir_enum_underlying_integer() = [
        "enum underlying type must be an integer type", "枚举的底层类型必须是整数类型"
    ];
    TUIR_BLOCK_BODY => tuir_block_body() = [
        "block literal requires a body", "Block 字面量需要函数体"
    ];
    TUIR_BLOCK_INCONSISTENT_RETURNS => tuir_block_inconsistent_returns() = [
        "inconsistent return types in block literal with no explicit result type", "未显式声明返回类型的 Block 字面量包含类型不一致的返回语句"
    ];
    TUIR_CALL_CALLEE_VALUE => tuir_call_callee_value() = [
        "call callee must be a value", "调用的目标必须是一个值"
    ];
    TUIR_LAYOUT_TYPEDEF_CYCLE => tuir_layout_typedef_cycle() = [
        "cyclic typedef in layout query", "查询布局时发现循环 typedef 定义"
    ];
    TUIR_OBJECT_TYPEDEF_CYCLE => tuir_object_typedef_cycle() = [
        "cyclic typedef in object declaration", "对象声明中存在循环 typedef 定义"
    ];
    TUIR_ARRAY_POINTER_TYPEDEF_CYCLE => tuir_array_pointer_typedef_cycle() = [
        "cyclic typedef in pointer-to-array type", "数组指针类型中存在循环 typedef 定义"
    ];
    TUIR_POINTER_POINTEE_TYPE => tuir_pointer_pointee_type() = [
        "pointer type requires a pointee type", "指针类型需要所指向对象的类型"
    ];
    TUIR_COMPLEX_LLVM_REQUIRED => tuir_complex_llvm_required() = [
        "C complex types require the TUIR LLVM backend", "C 复数类型需要 TUIR LLVM 后端"
    ];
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
    UNDECLARED_FUNCTION_CALL => undeclared_function_call(name) = [
        "call to undeclared function '{name}'; ISO C99 and later do not support implicit function declarations",
        "调用了未声明的函数 '{name}'。ISO C99 及后续标准不支持隐式函数声明"
    ];
    PASS_INCOMPATIBLE_NULLPTR => pass_incompatible_nullptr(target) = [
        "passing 'nullptr_t' to parameter of incompatible type '{target}'",
        "无法将 'nullptr_t' 传给类型不兼容的形参 '{target}'"
    ];
    EXPECTED_STATEMENT_EXPR_BRACE => expected_statement_expr_brace() = [
        "expected '}}' in statement expression", "语句表达式内缺少 '}}'"
    ];
    EXPECTED_STATEMENT_EXPR_PAREN => expected_statement_expr_paren() = [
        "expected ')' after statement expression", "语句表达式后缺少 ')'"
    ];
    EXPECTED_INITIALIZER_FIELD => expected_initializer_field() = [
        "expected field name after '.' in designated initializer", "指定初始化器中的 '.' 后需要字段名"
    ];
    EXPECTED_INITIALIZER_DESIGNATOR => expected_initializer_designator() = [
        "expected designator ('.field' or '[index]') in designated initializer", "指定初始化器中需要 '.field' 或 '[index]' 形式的指示符"
    ];
    EXPECTED_ASYNC_BLOCK_CARET => expected_async_block_caret() = [
        "expected '^' after 'async' return type", "'async' 返回类型后缺少 '^'"
    ];
    EXPECTED_GENERIC_ASSOCIATION => expected_generic_association() = [
        "expected a type-name or 'default' in generic association", "泛型选择的关联项需要类型名或 'default'"
    ];
    EXPECTED_ASM_LABEL_OPEN => expected_asm_label_open() = [
        "expected '(' after asm label", "asm 标签后缺少 '('"
    ];
    EXPECTED_ASM_LABEL_STRING => expected_asm_label_string() = [
        "expected string literal in asm label", "asm 标签中需要字符串字面量"
    ];
    EXPECTED_ASM_LABEL_CLOSE => expected_asm_label_close() = [
        "expected ')' after asm label", "asm 标签后缺少 ')'"
    ];
    EXPECTED_ASM_TEMPLATE => expected_asm_template() = [
        "expected string literal in asm template", "asm 模板中需要字符串字面量"
    ];
    EXPECTED_ASM_CONSTRAINT => expected_asm_constraint() = [
        "expected constraint string in asm operand", "asm 操作数需要约束字符串"
    ];
    EXPECTED_ASM_OPERAND_EXPR => expected_asm_operand_expr() = [
        "expected expression in asm operand", "asm 操作数中需要表达式"
    ];
    EXPECTED_ASM_GOTO_LABEL => expected_asm_goto_label() = [
        "expected identifier label in asm goto", "asm goto 中需要用标识符指定标签"
    ];
    EXPECTED_THROWS_CLOSE => expected_throws_close() = [
        "expected ')' after throws(...)", "throws(...) 缺少右括号 ')'"
    ];
    EXPECTED_THROWS_TYPE_OR_SEMICOLON => expected_throws_type_or_semicolon() = [
        "expected '('type')' or ';' after throws", "throws 后应为 '(类型)' 或 ';'"
    ];
    EXPECTED_SYNCHRONIZED_OPEN => expected_synchronized_open() = [
        "expected '(' after '@synchronized'", "'@synchronized' 后缺少 '('"
    ];
    EXPECTED_STATIC_ASSERT_OPEN => expected_static_assert_open() = [
        "expected '(' after '_Static_assert'", "'_Static_assert' 后缺少 '('"
    ];
    EXPECTED_STATIC_ASSERT_CLOSE => expected_static_assert_close() = [
        "expected ')' after static assertion", "静态断言后缺少 ')'"
    ];
    EXPECTED_LINKAGE_BLOCK_FUNCTION => expected_linkage_block_function() = [
        "expected function declaration in language linkage block", "语言链接块中需要函数声明"
    ];
    EXPECTED_LINKAGE_BLOCK_CLOSE => expected_linkage_block_close() = [
        "expected '}}' after language linkage block", "语言链接块末尾缺少 '}}'"
    ];
    EXPECTED_LINKAGE_FUNCTION => expected_linkage_function() = [
        "expected function declaration after language linkage specifier", "语言链接说明符后需要函数声明"
    ];
    EXPECTED_EXPORT_DECLARATION => expected_export_declaration() = [
        "expected a namespace, class interface, or non-static function after '@export'", "'@export' 后需要命名空间、类接口或非静态函数"
    ];
    EXPECTED_ATTRIBUTE_OPEN => expected_attribute_open() = [
        "expected '[[' to begin an attribute specifier", "属性说明符应以 '[[' 开头"
    ];
    UNFINISHED_EMPTY_BRACKET_LIST => unfinished_empty_bracket_list() = [
        "incomplete '[[]]': add a statement or ';' after the attribute list, or fill in the message receiver and selector", "'[[]]' 尚未写完：请在属性列表后补上语句或 ';'，或者填写消息接收者和选择子"
    ];
    EXPECTED_ATTRIBUTE_NAME => expected_attribute_name() = [
        "expected an attribute name", "此处需要属性名"
    ];
    EXPECTED_SCOPED_ATTRIBUTE_NAME => expected_scoped_attribute_name() = [
        "expected an attribute name after '::'", "'::' 后需要属性名"
    ];
    EXPECTED_ATTRIBUTE_LIST_CLOSE => expected_attribute_list_close() = [
        "expected ']' closing the attribute list", "属性列表末尾缺少 ']'"
    ];
    EXPECTED_ATTRIBUTE_CLOSE => expected_attribute_close() = [
        "expected ']]' closing the attribute specifier", "属性说明符末尾缺少 ']]'"
    ];
    EXPECTED_ATTRIBUTE_ARGS_CLOSE => expected_attribute_args_close() = [
        "expected ')' closing the attribute arguments", "属性参数末尾缺少 ')'"
    ];
    UNTERMINATED_ATTRIBUTE_ARGUMENT_GROUP => unterminated_attribute_argument_group() = [
        "unterminated group in attribute arguments", "属性参数中的分组缺少结束定界符"
    ];
    EXPECTED_ALIGNAS_OPEN => expected_alignas_open() = [
        "expected '(' after '_Alignas'", "'_Alignas' 后缺少 '('"
    ];
    EXPECTED_AUTO_IDENTIFIER => expected_auto_identifier() = [
        "expected identifier in 'auto' declaration", "'auto' 声明中需要标识符"
    ];
    EXPECTED_DECLARATOR => expected_declarator() = [
        "expected declarator after declaration specifiers", "声明说明符后需要声明符"
    ];
    EXPECTED_AUTO_DECLARATOR_CLOSE => expected_auto_declarator_close() = [
        "expected ')' after 'auto' declarator", "'auto' 声明符后缺少 ')'"
    ];
    EXPECTED_DECLARATION_LIST_IDENTIFIER => expected_declaration_list_identifier() = [
        "expected identifier in declaration list", "声明列表中需要标识符"
    ];
    EXPECTED_TYPEDEF_IDENTIFIER => expected_typedef_identifier() = [
        "expected identifier in typedef declarator", "typedef 声明符中需要标识符"
    ];
    EXPECTED_ENUM_UNDERLYING_TYPE => expected_enum_underlying_type() = [
        "expected a type name after ':' in enum", "enum 中的 ':' 后需要类型名"
    ];
    EXPECTED_ENUM_UNDERLYING_TYPE_BRACE => expected_enum_underlying_type_brace() = [
        "expected '{{' after the enum's underlying type", "枚举的底层类型后缺少 '{{'"
    ];
    EXPECTED_QUALIFIED_IDENTIFIER => expected_qualified_identifier() = [
        "expected identifier after '::'", "'::' 后需要标识符"
    ];
    EXPECTED_TYPE_PARAMETERS_CLOSE => expected_type_parameters_close() = [
        "expected '>' after type parameters", "类型参数列表后缺少 '>'"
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
    CLASS_IMPLEMENTATION_SUPERCLASS => class_implementation_superclass() = [
        "class implementation may not have super class", "类实现不能指定父类"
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
    MISSING_IMPLEMENTATION_INTERFACE => missing_implementation_interface(name) = [
        "cannot find interface declaration for '{name}'",
        "找不到 '{name}' 的 @interface 声明"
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
    TUIR_CONSTRUCTOR_HOSTED => tuir_constructor_hosted() = [
        "GNU constructors require hosted mode", "GNU constructor 属性需要宿主模式"
    ];
    TUIR_CONSTRUCTOR_C_ADAPTER => tuir_constructor_c_adapter() = [
        "TUIR C backend does not support GNU constructor functions", "TUIR C 后端暂不支持带 GNU constructor 属性的函数"
    ];
    TUIR_CONSTRUCTOR_SIGNATURE => tuir_constructor_signature() = [
        "GNU constructor requires a non-inline, synchronous C function definition returning void with no parameters, other than main",
        "GNU constructor 需要非内联、同步、无参数且返回 void 的 C 函数定义，且函数不能是 main"
    ];
    TUIR_CONSTRUCTOR_WEAK => tuir_constructor_weak() = [
        "GNU constructor functions cannot be weak in TUIR", "TUIR 中带 GNU constructor 属性的函数不能是弱符号"
    ];
    TUIR_STATEMENT_EXPR_C_ADAPTER => tuir_statement_expr_c_adapter() = [
        "statement expression `({{ ... }})` is outside the TUIR C adapter slice", "TUIR C 适配器暂不支持语句表达式 `({{ ... }})`"
    ];
    TUIR_STATEMENT_EXPR_BODY => tuir_statement_expr_body() = [
        "unsupported statement in a TUIR statement expression; supported control flow is if, loops, and switches with targets inside the expression",
        "TUIR 语句表达式支持 if、循环和 switch，控制流目标须在表达式内部"
    ];
    TUIR_STATEMENT_EXPR_VOID => tuir_statement_expr_void() = [
        "void statement expression cannot be used as a TUIR value", "void 语句表达式不能用作 TUIR 值"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_placeholders_match_declared_arguments() {
        let arguments = ["name", "count"];
        assert!(template_matches_arguments(
            "{count}: {name}, {name}",
            arguments
        ));
        assert!(template_matches_arguments("{{name}}", []));

        for template in [
            "{count}: {naem}",
            "{name}",
            "{{name}} {count}",
            "{name} {count} {",
            "{name} {count} }",
            "{name} {count} {}",
            "{name} {count} {name{count}",
        ] {
            assert!(
                !template_matches_arguments(template, arguments),
                "{template}"
            );
        }
    }

    #[test]
    fn template_renders_literal_braces_and_placeholders() {
        let template = "{{{name}}} {{ ... }}";
        assert!(template_matches_arguments(template, ["name"]));
        assert_eq!(
            format_message(template, &[("name", &"value")]),
            "{value} { ... }"
        );
        assert_eq!(
            expected_enum_underlying_type_brace().english(),
            "expected '{' after the enum's underlying type"
        );
        assert_eq!(
            expected_statement_expr_brace().english(),
            "expected '}' in statement expression"
        );
    }
}

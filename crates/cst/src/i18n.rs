use std::fmt::Display;

pub struct Message {
    pub(crate) english: String,
    pub(crate) chinese: Option<String>,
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
        "Block 调用的第 {index} 个实参类型不兼容：实际为 '{actual}'，应为 '{expected}'"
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
}

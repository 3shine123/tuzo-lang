use std::env;
use std::fmt::Display;

#[derive(Clone, Copy)]
enum Language {
    English,
    Chinese,
}

impl Language {
    const fn index(self) -> usize {
        match self {
            Self::English => 0,
            Self::Chinese => 1,
        }
    }
}

type Translations = [&'static str; 2];

fn translate(table: &Translations) -> &'static str {
    table[language().index()]
}

use cst::i18n::format_message;

macro_rules! messages {
    ($($table:ident => $name:ident($($arg:ident),*) = [$english:literal, $chinese:literal];)+) => {
        $(
            const $table: Translations = [$english, $chinese];
            pub fn $name($($arg: impl Display),*) -> String {
                let template = translate(&$table);
                format_message(template, &[$((stringify!($arg), &$arg)),*])
            }
        )+
    };
}

messages! {
    VERSION => version(version) = ["tuzoc version {version}", "tuzoc 版本 {version}"];
    UNSUPPORTED_SHELL => unsupported_shell(shell) = ["unsupported shell '{shell}' (try bash, zsh, fish, powershell, elvish)", "不支持的 shell '{shell}'（可选 bash、zsh、fish、powershell、elvish）"];
    MISSING_SHELL => missing_shell() = ["-gen-completions requires a shell name (bash|zsh|fish|powershell|elvish)", "-gen-completions 需要 shell 名称（bash|zsh|fish|powershell|elvish）"];
    UNSUPPORTED_STANDARD => unsupported_standard(value) = ["unsupported -std= value '{value}'", "不支持的 -std= 值 '{value}'"];
    MISSING_STANDARD => missing_standard() = ["-std requires its value joined with '=' (e.g. -std=c23)", "-std 的值必须使用等号连接（例如 -std=c23）"];
    EXCEPTION_MODE => exception_mode(mode) = ["-eh expects 'checked', 'sjlj' or 'legacy' (got '{mode}')", "-eh 仅接受 'checked'、'sjlj' 或 'legacy'（收到 '{mode}'）"];
    MANIFEST_PATH => manifest_path(flag) = ["{flag} expects a manifest file path", "{flag} 需要清单文件路径"];
    FILE_PATH => file_path(flag) = ["{flag} expects a file path", "{flag} 需要文件路径"];
    GENERIC_INSTANTIATION => generic_instantiation() = ["--generic-instantiation expects Class<Args>", "--generic-instantiation 需要 Class<Args> 格式的类型"];
    MISSING_BACKEND => missing_backend() = ["-backend requires a mode (clang, portable, or gcc)", "-backend 需要后端名称（clang、portable 或 gcc）"];
    UNKNOWN_BACKEND => unknown_backend(backend) = ["unknown backend '{backend}' (try clang, portable, or gcc)", "未知后端 '{backend}'（可选 clang、portable、gcc）"];
    UNSUPPORTED_OPTION => unsupported_option(option) = ["unsupported TUIR CLI option {option}", "TUIR 不支持命令行选项 {option}"];
    MISSING_VALUE => missing_value(flag) = ["-{flag} requires a value", "-{flag} 需要指定参数值"];
    MISSING_SOURCE_LANGUAGE => missing_source_language() = ["-x requires c, tuzo, tuir or llvm-ir", "-x 需要指定 c、tuzo、tuir 或 llvm-ir"];
    SOURCE_LANGUAGE => source_language(language) = ["unsupported source language '{language}'; expected c, tuzo, tuir or llvm-ir", "不支持的源语言 '{language}'，应为 c、tuzo、tuir 或 llvm-ir"];
    HEADER_REPORT_ONCE => header_report_once() = ["--header-report takes no value and may appear once", "--header-report 不接受参数值，且只能指定一次"];
    EXCLUSIVE_OUTPUTS => exclusive_outputs() = ["TUIR output actions are mutually exclusive and take no value", "TUIR 输出模式互斥，且不接受参数值"];
    IR_OUTPUT_REQUIRES_S => ir_output_requires_s(flag) = ["{flag} requires -S", "{flag} \u{9700}\u{8981}\u{914d}\u{5408} -S \u{4f7f}\u{7528}"];
    PIPELINE => pipeline() = ["-pipeline accepts only legacy; TUIR is the default", "-pipeline 仅接受 legacy，默认使用 TUIR"];
    LLVM_PIPELINE => llvm_pipeline() = ["-emit-llvm requires the default TUIR pipeline", "-emit-llvm 需要默认的 TUIR 管线"];
    TUIR_PIPELINE => tuir_pipeline() = ["TUIR backend, target and output options require the default TUIR pipeline", "TUIR 的后端、目标和输出选项需要默认的 TUIR 管线"];
    TUIR_BACKEND => tuir_backend() = ["-tuir-backend expects c or llvm", "-tuir-backend 仅接受 c 或 llvm"];
    OUTPUT_BACKEND => output_backend() = ["output action does not match -tuir-backend", "输出模式与 -tuir-backend 不匹配"];
    ASSEMBLY_INPUT => assembly_input() = ["-asm requires an assembly or object file", "-asm 需要汇编文件或目标文件"];
    NO_INPUT => no_input() = ["No input file specified", "未指定输入文件"];
    NO_FLAGS => no_flags(label) = ["No {label} flags available.", "没有可用的{label}选项。"];
    CANNOT_READ => cannot_read(path, error) = ["cannot read {path}: {error}", "无法读取 {path}：{error}"];
    CANNOT_WRITE => cannot_write(path, error) = ["cannot write {path}: {error}", "无法写入 {path}：{error}"];
}

messages! {
    SPAWN_FAILED => spawn_failed(path, error) = ["failed to spawn tuzoc for {path}: {error}", "无法启动 tuzoc 处理 {path}：{error}"];
    TRANSPILE_FAILED => transpile_failed(path) = ["transpiling {path} failed", "转译 {path} 失败"];
    INVALID_MANIFEST => invalid_manifest(path) = ["--template-manifest {path} is not a usable template manifest", "--template-manifest 指定的 {path} 不是有效的模板清单"];
    PROGRAM_SIGNAL => program_signal(signal, name) = ["program terminated by signal {signal} ({name})", "程序被信号 {signal}（{name}）终止"];
    PROGRAM_ABNORMAL => program_abnormal() = ["program terminated abnormally", "程序异常终止"];
    CANNOT_EXECUTE => cannot_execute(path, error) = ["cannot execute {path}: {error}", "无法执行 {path}：{error}"];
    CANNOT_READ_TEMPLATE => cannot_read_template(path, name, error) = ["template manifest names {path} for {name} but it cannot be read: {error}", "模板清单为 {name} 指定了 {path}，但该文件无法读取：{error}"];
    CANNOT_WRITE_WRAPPER => cannot_write_wrapper(path, error) = ["cannot write template wrapper {path}: {error}", "无法写入模板包装文件 {path}：{error}"];
    CANNOT_INSTANTIATE => cannot_instantiate(name, path) = ["cannot instantiate {name} from {path}", "无法从 {path} 实例化 {name}"];
    CANNOT_WRITE_TEMP_C => cannot_write_temp_c(error) = ["cannot write temporary C file: {error}", "无法写入临时 C 文件：{error}"];
    CANNOT_EXECUTE_CLANG => cannot_execute_clang(error) = ["failed to execute clang: {error}", "无法执行 clang：{error}"];
    CANNOT_FORWARD_OUTPUT => cannot_forward_output(error) = ["cannot forward compiler output: {error}", "无法转发编译器输出：{error}"];
    COMPILE_FAILED => compile_failed() = ["Compilation failed", "编译失败"];
    CANNOT_READ_SELECTION => cannot_read_selection() = ["error reading input", "读取选项输入失败"];
    CANNOT_RESTART => cannot_restart(error) = ["error re-executing tuzoc: {error}", "无法重新执行 tuzoc：{error}"];
    INVALID_SELECTION => invalid_selection(value) = ["Invalid selection: {value}", "选择无效：{value}"];
    MULTIPLE_REWRITE_INPUTS => multiple_rewrite_inputs() = ["multiple inputs are supported in compile mode only — run one -rewrite-tuzo per file", "只有编译模式支持多个输入，请对每个文件分别运行 -rewrite-tuzo"];
    UNKNOWN_ARGUMENT => unknown_argument(arg) = ["Unknown argument: {arg}", "未知参数：{arg}"];
    HEADER_REPORT_INPUT => header_report_input() = ["--header-report requires -S -emit-tuir with a single source input", "--header-report 需要 -S -emit-tuir 和单个源文件"];
    ASSEMBLY_MODE => assembly_mode() = ["-S requires ordinary compilation, without other output modes", "-S 需要普通编译模式，且不能与其他输出模式同时使用"];
    ASSEMBLY_SINGLE_SOURCE => assembly_single_source() = ["-S requires one source input and no link inputs", "-S 只接受一个源文件，且不能指定链接输入"];
    SCALAR_CODEGEN_OPTION => scalar_codegen_option() = ["unsupported code generation option for the TUIR scalar CLI slice", "当前 TUIR 命令行模式不支持此代码生成选项"];
    LLVM_RUN => llvm_run() = ["TUIR run requires -tuir-backend llvm", "TUIR 的 run 命令需要 -tuir-backend llvm"];
    USE_LEGACY_PIPELINE => use_legacy_pipeline() = ["unsupported option for the TUIR CLI; use -pipeline legacy for the generated-C pipeline", "TUIR 不支持此选项，可使用 -pipeline legacy 走生成 C 的管线"];
    FREESTANDING_BACKEND => freestanding_backend() = ["-ffreestanding requires the TUIR LLVM backend — the TUIR C adapter does not support freestanding output; use `-tuir-backend llvm`", "-ffreestanding 需要 TUIR LLVM 后端，TUIR C 后端不支持裸机输出，请使用 `-tuir-backend llvm`"];
    CONFLICTING_ACTIONS => conflicting_actions() = ["TUIR output actions are mutually exclusive", "TUIR 的输出模式互斥"];
    OBJECT_LINK_MODE => object_link_mode() = ["object inputs require TUIR link mode", "TUIR 只有在链接模式下才接受目标文件"];
    MULTIPLE_LLVM_INPUTS => multiple_llvm_inputs() = ["multiple source inputs require TUIR LLVM executable output", "多个源文件需要使用 TUIR LLVM 生成可执行文件"];
    TRACE_SINGLE_SOURCE => trace_single_source() = ["-trace-refcount traces one translation unit; drop the extra inputs", "-trace-refcount 只跟踪一个翻译单元，请移除多余输入"];
    CANNOT_LOCATE_FOR_MULTI_TU => cannot_locate_for_multi_tu(error) = ["cannot locate tuzoc for multi-TU transpile: {error}", "无法找到 tuzoc 进行多翻译单元转译：{error}"];
    MISSING_AST => missing_ast() = ["front end did not produce an AST", "前端未生成 AST"];
    CANNOT_CREATE_RUN_DIR => cannot_create_run_dir(error) = ["cannot create temporary run directory: {error}", "无法创建临时运行目录：{error}"];
    CANNOT_WRITE_DEMANDS => cannot_write_demands(path, error) = ["cannot write generic demands to {path}: {error}", "无法将泛型实例化需求写入 {path}：{error}"];
    CANNOT_LOCATE_FOR_TEMPLATE => cannot_locate_for_template(error) = ["cannot locate tuzoc for the template pass: {error}", "无法找到 tuzoc 执行模板实例化：{error}"];
    OUTPUT_OVERWRITES_INPUT => output_overwrites_input() = ["output must not overwrite the input source", "输出路径不能覆盖输入源文件"];
    REWRITE_FOR_C_OUTPUT => rewrite_for_c_output() = ["use -rewrite-tuzo to output C code", "请使用 -rewrite-tuzo 输出 C 代码"];
    RUN_WITH_OUTPUT_ACTION => run_with_output_action() = ["tuzoc run cannot be combined with TUIR output actions", "tuzoc run 不能与 TUIR 输出模式同时使用"];
    TARGET_BOUND_TEXT_EXPORT => target_bound_text_export() = ["target-bound TUIR text export is not implemented; omit -target", "暂不支持指定目标的 TUIR 文本导出，请省略 -target"];
    LLVM_REQUIRES_CLANG => llvm_requires_clang() = ["TUIR LLVM requires the clang toolchain", "TUIR LLVM 需要 clang 工具链"];
}

messages! {
    CANNOT_QUERY_TARGET => cannot_query_target(error) = ["cannot query target: {error}", "无法查询目标：{error}"];
    CANNOT_QUERY_LLVM_TARGET => cannot_query_llvm_target(error) = ["cannot query LLVM target: {error}", "无法查询 LLVM 目标：{error}"];
    CANNOT_WRITE_OUTPUT => cannot_write_output(error) = ["cannot write output: {error}", "无法写入输出：{error}"];
    CANNOT_WRITE_TOOLCHAIN_INPUT => cannot_write_toolchain_input(error) = ["cannot write toolchain input: {error}", "无法写入工具链输入：{error}"];
    CANNOT_STAGE_DEBUG_OUTPUT => cannot_stage_debug_output(error) = ["cannot stage debug output: {error}", "无法暂存调试输出：{error}"];
    CANNOT_EXECUTE_TOOLCHAIN => cannot_execute_toolchain(error) = ["cannot execute toolchain: {error}", "无法执行工具链：{error}"];
    CANNOT_EXECUTE_DSYMUTIL => cannot_execute_dsymutil(error) = ["cannot execute dsymutil: {error}", "无法执行 dsymutil：{error}"];
    CANNOT_STAGE_EXISTING_DEBUG_OUTPUT => cannot_stage_existing_debug_output(error) = ["cannot stage existing debug output: {error}", "无法暂存现有调试输出：{error}"];
    CANNOT_PUBLISH_OUTPUT => cannot_publish_output(error) = ["cannot publish output: {error}", "无法发布输出：{error}"];
    INVALID_TOOLCHAIN_TARGET => invalid_toolchain_target() = ["invalid toolchain target", "工具链目标无效"];
    MISSING_LLVM_TARGET => missing_llvm_target() = ["missing target triple in toolchain LLVM output", "工具链的 LLVM 输出缺少目标三元组"];
    LINK_INPUTS_REQUIRE_EXECUTABLE => link_inputs_require_executable() = ["link inputs require TUIR executable output", "链接输入需要 TUIR 可执行文件输出模式"];
    TUIR_TOOLCHAIN_FAILED => tuir_toolchain_failed() = ["TUIR toolchain compilation failed", "TUIR 工具链编译失败"];
    LINK_FAILED => link_failed() = ["linking failed", "链接失败"];
    LINK_INPUT_SOURCE => link_input_source(object, source) = ["{object} was generated from {source}", "{object} 由 {source} 生成"];
    DSYMUTIL_FAILED => dsymutil_failed() = ["dsymutil failed", "dsymutil 执行失败"];
    INVALID_DSYM_BUNDLE => invalid_dsym_bundle() = ["existing debug output is not a dSYM bundle", "现有调试输出不是 dSYM 包"];
    TARGET_QUERY_FAILED => target_query_failed(error) = ["target query failed: {error}", "目标查询失败：{error}"];
    LLVM_TARGET_QUERY_FAILED => llvm_target_query_failed(error) = ["LLVM target query failed: {error}", "LLVM 目标查询失败：{error}"];
    TOOLCHAIN_TARGET_MISMATCH => toolchain_target_mismatch(target, requested) = ["TUIR scalar CLI currently requires toolchain target {target}; requested {requested}", "TUIR 当前要求工具链目标为 {target}，请求的目标为 {requested}"];
    UNSUPPORTED_TUIR_TARGET => unsupported_tuir_target(target) = ["unsupported TUIR scalar target {target}", "TUIR 不支持标量目标 {target}"];
    CANNOT_CREATE_OUTPUT => cannot_create_output(error) = ["cannot create output: {error}", "无法创建输出：{error}"];
    TUIR_NO_MODULES => tuir_no_modules() = ["TUIR produced no modules", "TUIR 未生成模块"];
    MISSING_OUTPUT_FILENAME => missing_output_filename() = ["missing output filename", "缺少输出文件名"];
    CANNOT_RESTORE_DSYM => cannot_restore_dsym(error, backup, restore) = ["cannot publish debug output: {error}; cannot restore previous dSYM from {backup}: {restore}", "无法发布调试输出：{error}，也无法从 {backup} 恢复之前的 dSYM：{restore}"];
    CANNOT_PUBLISH_DEBUG_OUTPUT => cannot_publish_debug_output(error) = ["cannot publish debug output: {error}", "无法发布调试输出：{error}"];
}

messages! {
    MAP_NEEDS_SIDECAR => map_needs_sidecar(command) = ["{command} needs a sidecar path", "{command} 需要源码映射文件路径"];
    MAP_NEEDS_SOURCE_POSITION => map_needs_source_position(command) = ["{command} needs <source-path:line>", "{command} 需要 <源文件路径:行号>"];
    MAP_NEEDS_C_LINE => map_needs_c_line() = ["to-tuzo needs a generated-C line (as <line> or <file.c:line>)", "to-tuzo 需要生成的 C 行号（<行号> 或 <file.c:行号>）"];
    MAP_INVALID_POSITION => map_invalid_position(pos_arg) = ["expected <source-path:line>, got '{pos_arg}'", "需要 <源文件路径:行号>，收到 '{pos_arg}'"];
    MAP_NEEDS_ASYNC_FUNCTION => map_needs_async_function() = ["async needs an async state-machine function name", "async 需要异步状态机函数名"];
    MAP_NEEDS_ASYNC_STATE => map_needs_async_state() = ["async needs a state number", "async 需要状态编号"];
    MAP_NEEDS_C_COLUMN => map_needs_c_column() = ["column needs a generated-C column number", "column 需要生成的 C 列号"];
    MAP_UNKNOWN_COMMAND => map_unknown_command(other) = ["unknown map subcommand '{other}'", "未知的 map 子命令 '{other}'"];
    MAP_UNKNOWN_ASYNC_STATE => map_unknown_async_state(state, function, hint) = ["no async state {state} for function '{function}' ({hint})", "函数 '{function}' 没有异步状态 {state}（{hint}）"];
    MAP_INVALID_LINE => map_invalid_line(value) = ["'{value}' is not a line number", "'{value}' 不是有效的行号"];
    MAP_INVALID_STATE => map_invalid_state(value) = ["'{value}' is not a state number", "'{value}' 不是有效的状态编号"];
    MAP_INVALID_COLUMN => map_invalid_column(value) = ["'{value}' is not a column number", "'{value}' 不是有效的列号"];
    MAP_NEEDS_GENERATED_PATH => map_needs_generated_path() = ["--generated requires a path", "--generated 需要文件路径"];
    MAP_UNKNOWN_FLAG => map_unknown_flag(other) = ["unknown flag '{other}'", "未知选项 '{other}'"];
    MAP_STALE => map_stale(generated, path) = ["stale source map: {generated} does not match the hash recorded in {path} (rebuild with -np-map, or pass --ignore-stale)", "源码映射已过期：{generated} 与 {path} 中记录的哈希不匹配（请用 -np-map 重新构建，或传入 --ignore-stale）"];
    MAP_NO_SOURCE_POSITION => map_no_source_position(c_line) = ["generated-C line {c_line} has no Tuzo source position (synthetic region, out of the mapped range, or past the last #line)", "生成的 C 第 {c_line} 行没有对应的 Tuzo 位置（可能是合成代码、超出映射范围或位于最后一条 #line 之后）"];
    MAP_UNKNOWN_SOURCE => map_unknown_source(path, sources) = ["'{path}' is not a source of this build (sources: {sources})", "'{path}' 不是本次构建的源文件（源文件：{sources}）"];
    MAP_NO_C_LINES => map_no_c_lines(path, line, range) = ["{path}:{line} compiled to no generated C lines (mapped range is {range})", "{path}:{line} 未生成对应的 C 行（映射范围：{range}）"];
    MAP_UNKNOWN_SOURCE_ID => map_unknown_source_id(state, source_id) = ["state {state} refers to unknown source id {source_id}", "状态 {state} 引用了未知的源文件 ID {source_id}"];
    MAP_NO_EXPRESSION => map_no_expression(c_col, path, line) = ["no expression starts at or before column {c_col} on {path}:{line}", "{path}:{line} 在第 {c_col} 列及之前没有表达式起点"];
    MAP_NO_ASYNC_STATES => map_no_async_states() = ["this sidecar has no async states (non-async build, or map version 1)", "此源码映射没有异步状态（非异步构建或映射版本为 1）"];
    MAP_KNOWN_ASYNC_FUNCTIONS => map_known_async_functions(functions) = ["known async functions: {functions}", "已知异步函数：{functions}"];
    MAP_EMPTY_RANGE => map_empty_range() = ["empty", "空"];
}

const MAP_HELP: Translations = [
    r#"usage: tuzoc map to-tuzo <sidecar.tuzo.map> <c-line|file.c:line> [--generated <c.c>] [--json]
       tuzoc map to-c    <sidecar.tuzo.map> <source-path:line> [--json]
       tuzoc map async   <sidecar.tuzo.map> <function> <state> [--json]
       tuzoc map column  <sidecar.tuzo.map> <source-path:line> <c-column> [--json]
       tuzoc map info    <sidecar.tuzo.map> [--generated <c.c>] [--json]

Maps generated-C positions back to Tuzo source and Tuzo breakpoints to generated C,
reading the versioned sidecar written by `tuzoc -np-map`. Exit 0 = answer printed,
1 = no answer or stale sidecar, 2 = usage error.
"#,
    r#"用法： tuzoc map to-tuzo <sidecar.tuzo.map> <c-line|file.c:line> [--generated <c.c>] [--json]
       tuzoc map to-c    <sidecar.tuzo.map> <source-path:line> [--json]
       tuzoc map async   <sidecar.tuzo.map> <function> <state> [--json]
       tuzoc map column  <sidecar.tuzo.map> <source-path:line> <c-column> [--json]
       tuzoc map info    <sidecar.tuzo.map> [--generated <c.c>] [--json]

查询生成的 C 与 Tuzo 源码之间的位置映射。映射由 tuzoc -np-map 生成。
退出码 0 表示已输出结果，1 表示无结果或映射已过期，2 表示用法有误。
"#,
];

pub fn map_help() -> &'static str {
    translate(&MAP_HELP)
}

messages! {
    MAP_INFO_VERSION => map_info_version(value) = ["version:        {value}", "版本：{value}"];
    MAP_INFO_GENERATOR => map_info_generator(value) = ["generator:      {value}", "生成器：{value}"];
    MAP_INFO_PRIMARY_SOURCE => map_info_primary_source(value) = ["primary source: {value}", "主源文件：{value}"];
    MAP_INFO_GENERATED => map_info_generated(value) = ["generated C:    {value}", "生成的 C：{value}"];
    MAP_INFO_SOURCES => map_info_sources(value) = ["sources:        {value}", "源文件数：{value}"];
    MAP_INFO_EXPR_POINTS => map_info_expr_points(value) = ["expr points:    {value}", "表达式位置数：{value}"];
    MAP_INFO_ASYNC_STATES => map_info_async_states(value) = ["async states:   {value}", "异步状态数：{value}"];
    MAP_INFO_ASYNC_FUNCTIONS => map_info_async_functions(value) = ["async functions: {value}", "异步函数：{value}"];
    MAP_INFO_MAPPINGS => map_info_mappings(source, synthetic) = ["mappings:       {source} source, {synthetic} synthetic", "映射数：{source} 条源码映射，{synthetic} 条合成映射"];
    MAP_INFO_STALE => map_info_stale() = ["status:         STALE (generated C no longer matches the recorded hash)", "状态：已过期（生成的 C 与记录的哈希不匹配）"];
    VERBOSE_TRANSPILE => verbose_transpile(value) = ["transpiling TU: {value}", "正在转译编译单元：{value}"];
    VERBOSE_INSTANTIATE => verbose_instantiate(value) = ["instantiating template specialization: {value}", "正在生成模板特化实例：{value}"];
    VERBOSE_COMPILING => verbose_compiling(value) = ["compiling with {value}...", "正在使用 {value} 编译……"];
    VERBOSE_BARE_METAL => verbose_bare_metal() = ["  bare-metal mode: skipping runtime.c", "  裸机模式：跳过 runtime.c"];
    VERBOSE_SHARED => verbose_shared() = ["  shared-library mode: skipping runtime.c", "  共享库模式：跳过 runtime.c"];
    VERBOSE_LEGACY_EH => verbose_legacy_eh() = ["  legacy EH: compiling runtime.c with __TUZO_ASYNC_M2", "  旧异常后端：使用 __TUZO_ASYNC_M2 编译 runtime.c"];
    VERBOSE_FORCE_LOAD => verbose_force_load() = ["  force-load unsupported; relying on -ltuzofoundation", "  工具链不支持强制加载，改用 -ltuzofoundation"];
    VERBOSE_AUTO_FOUNDATION => verbose_auto_foundation(value) = ["  auto-linking Foundation from {value}", "  从 {value} 自动链接 Foundation"];
    VERBOSE_SOURCE_MAP => verbose_source_map(value) = ["wrote source map {value}", "已写入源码映射 {value}"];
    VERBOSE_FORCE_FOUNDATION => verbose_force_foundation(path) = ["  force-linking explicit Foundation archive {path}", "  强制链接指定的 Foundation 归档 {path}"];
    VERBOSE_TEMPLATE_PASS => verbose_template_pass(demand, path) = ["template pass: {demand} → {path}", "模板实例化：{demand} → {path}"];
    VERBOSE_TUIR_TARGET => verbose_tuir_target(backend, target) = ["TUIR {backend} target {target}", "TUIR {backend} 目标 {target}"];
    NATIVE_LINK_OPTIONS_REQUIRE_EXECUTABLE => native_link_options_require_executable() = ["-static and -e require native executable linking", "-static 和 -e 需要原生可执行文件链接模式"];
    NATIVE_STATIC_REQUIRES_FREESTANDING => native_static_requires_freestanding() = ["-static requires -ffreestanding on macOS", "macOS 上的 -static 需要 -ffreestanding"];
}

messages! {
    FLAG_PICKER_TITLE => flag_picker_title(prefix) = ["=== Tuzo {prefix} flags ===", "=== Tuzo {prefix}选项 ==="];
    FLAG_PICKER_CANCEL_ITEM => flag_picker_cancel_item(index) = ["  {index}  (cancel)", "  {index}  （取消）"];
    FLAG_PICKER_PROMPT => flag_picker_prompt(max) = ["Select (1-{max}): ", "请选择（1-{max}）："];
    FLAG_PICKER_CANCELLED => flag_picker_cancelled() = ["Cancelled.", "已取消。"];
    FLAG_PICKER_SELECTED => flag_picker_selected(flag) = ["Selected: {flag}", "已选择：{flag}"];
}

pub fn tuzoc_flags() -> (FlagList, FlagList) {
    let descriptions = |flags: &[(&'static str, Translations)]| -> FlagList {
        flags
            .iter()
            .map(|(flag, translations)| (*flag, translate(translations)))
            .collect()
    };
    (
        descriptions(&SINGLE_DASH_FLAGS),
        descriptions(&DOUBLE_DASH_FLAGS),
    )
}

type FlagList = Vec<(&'static str, &'static str)>;

const SINGLE_DASH_FLAGS: [(&str, Translations); 24] = [
    ("-Werror", ["promote warnings to errors", "将警告视为错误"]),
    ("-Wall", ["report the warning family (unused entities and tautological comparisons)", "报告未使用项和恒真比较等警告"]),
    ("-emit-bridge-header", ["emit a C bridge header for calling Tuzo from C", "生成供 C 调用 Tuzo 的桥接头文件"]),
    ("-rewrite-tuzo", ["transpile to C only (no link)", "仅转译为 C，不链接"]),
    ("-ftuzo-arc", ["enable ARC (default)", "启用 ARC（默认）"]),
    ("-fno-tuzo-arc", ["disable ARC (MRC)", "关闭 ARC，使用手动引用计数"]),
    ("-fno-checker", ["skip type checking", "跳过类型检查"]),
    ("-eh", ["exception backend: checked (default), or sjlj/legacy for the old backend", "异常后端：默认 checked，sjlj 或 legacy 选择旧后端"]),
    ("-ffreestanding", ["bare-metal/freestanding output", "生成裸机程序"]),
    ("-nostdinc", ["pass -nostdinc to the C compiler (headers come from your -I dirs)", "跳过系统头文件路径，使用 -I 提供的目录"]),
    ("-std=c23", ["source dialect: c23 (the default) enables C23-only syntax (_BitInt); -std=c17 opts out", "选择 C 方言：默认 c23 支持 _BitInt，-std=c17 可关闭"]),
    ("-no-comments", ["omit readability comments in generated C (default: on)", "省略生成 C 中的可读性注释（默认保留）"]),
    ("-trace-refcount", ["print a static reference-count trace (no codegen)", "输出静态引用计数跟踪，不生成代码"]),
    ("-trace-max-iters", ["loop iterations in the refcount trace (default 2)", "引用计数跟踪的循环迭代次数（默认 2）"]),
    ("-trace-no-color", ["disable colors in the refcount trace", "关闭引用计数跟踪的颜色"]),
    ("-backend", ["C compiler backend (clang, portable, gcc)", "C 编译器后端（clang、portable、gcc）"]),
    ("-v", ["verbose transpilation", "显示详细转译信息"]),
    ("-o", ["output path (binary or .c)", "设置输出路径（可执行文件或 .c）"]),
    ("-I", ["add include dir", "添加头文件搜索目录"]),
    ("-L", ["add lib dir", "添加库搜索目录"]),
    ("-l", ["link a library (e.g. -l gmp; -I/-L/-l also accept joined form)", "链接库，例如 -lgmp；-I、-L 和 -l 均支持连写"]),
    ("-asm", ["link a real assembly file (repeatable)", "链接汇编文件，可重复指定"]),
    ("-S", ["emit assembly without assembling or linking", "仅输出汇编，不汇编或链接"]),
    ("-arch", ["target arch (e.g. -arch x86_64)", "设置目标架构，例如 x86_64"]),
];

const DOUBLE_DASH_FLAGS: [(&str, Translations); 2] = [
    (
        "--verbose",
        ["show verbose transpilation info", "显示详细转译信息"],
    ),
    ("--version", ["print version and exit", "显示版本并退出"]),
];

const DOUBLE_DASH: Translations = ["double-dash", "双短横线"];
const SINGLE_DASH: Translations = ["single-dash", "单短横线"];
const SEVERITY_ERROR: Translations = ["error", "错误"];
const SEVERITY_WARNING: Translations = ["warning", "警告"];
const SEVERITY_NOTE: Translations = ["note", "说明"];

pub fn flag_group(double_dash: bool) -> &'static str {
    translate(if double_dash {
        &DOUBLE_DASH
    } else {
        &SINGLE_DASH
    })
}

pub fn is_chinese() -> bool {
    matches!(language(), Language::Chinese)
}

pub fn severity(severity: cst::Severity) -> &'static str {
    translate(match severity {
        cst::Severity::Error => &SEVERITY_ERROR,
        cst::Severity::Warning => &SEVERITY_WARNING,
        cst::Severity::Note => &SEVERITY_NOTE,
    })
}

pub fn error(message: impl Display) {
    eprintln!("{}: {message}", severity(cst::Severity::Error));
}

fn language() -> Language {
    static LANGUAGE: std::sync::OnceLock<Language> = std::sync::OnceLock::new();
    *LANGUAGE.get_or_init(|| {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
            .into_iter()
            .filter_map(|key| env::var(key).ok())
            .find(|value| !value.trim().is_empty())
            .or_else(system_locale);
        let chinese = locale.is_some_and(|locale| {
            let language = locale
                .trim()
                .split(['-', '_', '.', '@', ':'])
                .next()
                .unwrap_or_default();
            ["zh", "yue", "cmn"]
                .iter()
                .any(|name| language.eq_ignore_ascii_case(name))
        });
        if chinese {
            Language::Chinese
        } else {
            Language::English
        }
    })
}

#[cfg(target_os = "macos")]
fn system_locale() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    text.lines()
        .nth(1)
        .map(|line| line.trim().trim_matches([',', '"']).to_owned())
}

#[cfg(windows)]
fn system_locale() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLocaleName(buffer: *mut u16, capacity: i32) -> i32;
    }
    let mut name = [0u16; 85];
    let length = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
    (length > 0).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_locale() -> Option<String> {
    None
}

const HELP: Translations = [HELP_EN, HELP_ZH];

pub fn help() -> &'static str {
    translate(&HELP)
}

const HELP_EN: &str = r#"Usage: tuzoc [command] [options] <input.tuzo> [more.tuzo|file.o|lib.a ...]

Commands:
  run                 Compile, run, then delete binary (legacy or TUIR LLVM)
                      With TUIR LLVM, put compiler options before the source file.
  map                 Translate between generated C and .tuzo positions (debugger
                      adapter over the -np-map sidecar):
                        tuzoc map to-tuzo <sidecar> <c-line|file.c:line> [--json]
                        tuzoc map to-c    <sidecar> <source-path:line> [--json]
                        tuzoc map info    <sidecar> [--json]
                        tuzoc map async   <sidecar> <state-fn> <state> [--json]
                        tuzoc map column  <sidecar> <source-path:line> <c-col> [--json]
                      A stale sidecar (generated C no longer matches its recorded
                      hash) is refused; --ignore-stale overrides. See
                      tools/tuzo_lldb.py for the LLDB front end.

  --gen-completions <shell>  Generate shell completions (bash, zsh, fish, powershell, elvish)

Modes (default: compile to binary):
  -rewrite-tuzo       Transpile to C only (no link; single input)
  -S -emit-tuir       Emit typed TUIR text (.tuir)
  -S -emit-llvm       Emit LLVM IR text (.ll)
  -header-report      Report parsed C header declarations as JSON; requires -S -emit-tuir
  -x c|tuzo|tuir|llvm-ir  Select the input language or IR format
                      IR input requires in-process LLVM on macOS arm64.
                      Use -S for assembly, -c for an object, or neither to link.
                      Example: tuzoc -x llvm-ir main.ll -c -o main.o
  -pipeline legacy    Use the source-to-C pipeline (default: TUIR to LLVM)
  -tuir-backend c|llvm Select TUIR adapter (default: llvm)
  -emit-c             Emit C from the TUIR C adapter
  -c                  Emit an object without linking (TUIR)
  -S                  Emit assembly unless paired with -emit-tuir or -emit-llvm
  -target TRIPLE      Require the native toolchain target (TUIR only)
  -std=<dialect>      Select C source dialect (default: c23)

Native Linking (in-process LLVM on macOS arm64, host executable output):
  -native-link        Invoke Apple ld directly (default for host LLVM builds
                      with no toolchain override, and for standalone IR)
  -static             Request static linking (requires native linking and -ffreestanding)
  -e <symbol>         Set the linker entry symbol (requires native linking)

Multi-TU (compile mode): extra positional .tuzo files become additional
translation units compiled and linked into the same binary; .o/.a files
are linked as-is. Example: tuzoc main.tuzo lib.tuzo -I include -o app
Transpilation Options:
  -o <path>                            Output path (binary or .c)
  -I <dir>                             Add include directory
  -D NAME[=VALUE], -DNAME[=VALUE]       Define an object-like macro
  -L <dir>                             Add lib directory
  -l <lib>                             Link a library (e.g. -l gmp)
                                       (-I/-L/-l also accept joined -I<path> form)
  -asm <file.s>                        Link a real assembly file (repeatable)
  -arch <target>                       Build for target arch (e.g. -arch x86_64)
  -v, --verbose                        Show verbose transpilation info
  -V, --version                        Print version and exit

Runtime Options:
  -ftuzo-arc                           Enable ARC (default)
  -g                                   Legacy: emit debug symbols (use with
                                     -line-directives for Tuzo source lines).
                                     LLVM: preserve local ARC operations; no DWARF.
  -O0|-O1|-O2|-O3|-Os|-Oz             Set optimization level. LLVM defaults to -O0;
                                     legacy defaults to -O3 (-O0 with -g).
  -line-directives                     Emit #line <file> in generated C so
                                     clang diagnostics point back at
                                     the .tuzo/.htu source (default: on)
  -fno-line-directives                 Disable #line emission: clang
                                     diagnostics then report <stdin>
                                     instead of .tuzo/.htu locations
  -np-map                              Emit a versioned .tuzo.map sidecar for
                                     each .tuzo input (one per TU), mapping
                                     generated C lines back to .tuzo/.htu sources
  -fno-dead-strip                      Keep unreferenced code/data at link
                                     time. Dead stripping is ON by default
                                     (-Wl,-dead_strip on macOS, --gc-sections
                                     elsewhere); freestanding and shared-library
                                     links skip it either way
  -fno-tuzo-arc                        Disable ARC (MRC)
  -ffreestanding                       Bare-metal/freestanding output
                                     (no libc headers, no TLS, no bundled
                                     runtime. The C compiler gets
                                     -ffreestanding -fno-builtin ... (NOT
                                     -nostdinc; see below).
  -nostdinc                            Pass -nostdinc to the C compiler:
                                     strip system include paths — all
                                     headers must come from -I dirs.
  -no-comments                         Omit the readability comments in the
                                     generated C code (comments are on by
                                     default).
  -backend <mode>                      C compiler backend (clang, portable, gcc)
                                     Default: clang
                                     portable: only gcc+clang common attributes
                                     gcc:   allow gcc-specific __attribute__
  -eh <mode>                           Exception backend:
                                     checked (default): flag + guard lowering,
                                       unwind-safe ARC, no setjmp/longjmp —
                                       works on bare metal
                                     legacy (alias: sjlj): old setjmp/longjmp
                                       backend, kept as a full rollback

Type Checking Options:
  -Wall                                Enable additional compiler warnings
  -Werror                              Treat warnings as errors
  -fno-checker                         Skip type checking

Refcount Trace (debug aid):
  -trace-refcount                      Print a static reference-count trace
                                     of each retained object, in source order.
  -trace-max-iters <N>                 Loop iterations in the trace (default 2)
  -trace-no-color                      Disable colors in the trace

Additional help:
  -h, --help                           Print this help and exit
"#;

const HELP_ZH: &str = r#"用法：tuzoc [命令] [选项] <源文件.tuzo> [其他.tuzo|对象文件.o|静态库.a ...]

命令：
  run                         编译并运行，随后删除临时可执行文件。使用 LLVM 时，编译选项放在源文件之前。
  map info <sidecar>          查看源码映射信息
  map to-tuzo <sidecar> <C行号|file.c:line>   从生成的 C 定位到 Tuzo 源码
  map to-c <sidecar> <path:line>             从 Tuzo 源码定位到生成的 C
  map async <sidecar> <state-fn> <state>     查询异步状态的源码位置
  map column <sidecar> <path:line> <c-col>  查询生成的 C 列对应的表达式位置
  map 支持 --json。映射过期时默认拒绝查询，可用 --ignore-stale 覆盖。
  --gen-completions <shell>   生成 bash、zsh、fish、powershell 或 elvish 补全脚本

编译与输出：
  -pipeline legacy            选择源码到 C 的管线（默认使用 TUIR → LLVM）
  -x c|tuzo|tuir|llvm-ir       选择输入语言或 IR 格式
                              IR 输入需要启用进程内 LLVM 的 macOS arm64 构建。
                              -S 生成汇编，-c 生成目标文件，两者都省略时链接。
                              示例：tuzoc -x llvm-ir main.ll -c -o main.o
  -tuir-backend c|llvm         选择 TUIR 后端（默认 llvm）
  -rewrite-tuzo               仅转译为 C，接受单个源文件
  -S -emit-tuir               输出类型化 TUIR 文本（.tuir）
  -S -emit-llvm               输出 LLVM IR 文本（.ll）
  -header-report              输出 C 头文件声明覆盖情况（JSON），须配合 -S -emit-tuir
  -emit-c                     由 TUIR C 后端输出 C
  -c                          生成目标文件，不链接（TUIR）
  -S                          默认输出汇编，也可与 -emit-tuir 或 -emit-llvm 组合
  -target <triple>             指定本机工具链目标（TUIR）
  -std=<标准>                  选择 C 方言（默认 c23，例如 c17、c99 或 c89）
  -o <路径>                    设置输出路径
  -I <目录>                    添加头文件搜索目录
  -D NAME[=VALUE], -DNAME[=VALUE] 定义对象式宏
  -L <目录>                    添加库搜索目录
  -l <库>                      链接指定的库（例如 -lgmp）
  -asm <文件.s>                链接汇编文件，可重复指定
  -arch <架构>                 指定目标架构（例如 x86_64）
  -backend clang|portable|gcc  选择 C 编译器后端（默认 clang）

原生链接（macOS arm64，需启用进程内 LLVM，用于生成本机可执行文件）：
  -native-link                直接调用 Apple ld。本机 LLVM 编译使用默认工具链时，
                              以及从独立 IR 生成可执行文件时，默认启用
  -static                     请求静态链接，需要原生链接和 -ffreestanding
  -e <符号>                   设置链接入口符号，需要原生链接

编译模式下可传入多个 Tuzo 源文件，每个单独编译后一起链接。.o 和 .a 直接参与链接。
示例：tuzoc main.tuzo lib.tuzo -I include -o app

运行时与调试：
  -ftuzo-arc / -fno-tuzo-arc   启用（默认）或关闭 ARC
  -Wall                       启用额外的编译警告
  -Werror                     将警告视为错误
  -fno-checker                跳过类型检查
  -eh checked|legacy          选择异常后端。默认 checked；sjlj 是 legacy 的别名
  -ffreestanding              生成裸机程序，由调用方提供运行时
  -nostdinc                   跳过系统头文件搜索路径，从 -I 指定的目录查找
  -g                          旧管线生成调试符号；LLVM 保留局部 ARC 操作
  -O0|-O1|-O2|-O3|-Os|-Oz      优化级别。LLVM 默认 -O0，旧管线默认 -O3（-g 时 -O0）
  -line-directives            在生成的 C 中输出 #line（默认）
  -fno-line-directives        关闭 #line 输出
  -np-map                     为每个输入生成 .tuzo.map 源码映射
  -fno-dead-strip             链接时保留未引用的代码和数据
  -no-comments                省略生成的 C 中的可读性注释
  -trace-refcount             静态跟踪对象引用计数
  -trace-max-iters <N>         设置跟踪中的循环迭代次数（默认 2）
  -trace-no-color             关闭跟踪颜色
  -v, --verbose               显示详细编译信息
  -V, --version               显示版本并退出
  -h, --help                  显示帮助并退出
"#;

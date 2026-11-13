use tuzoc::pipeline::Pipeline;

#[test]
fn link_symbols_preserve_kind_boundaries_and_function_addresses() {
    let source = "@namespace A\nint value(void) { return 1; }\n@namespace B\n@interface C : tuzo_root\n- (int)value;\n+ (int)answer;\n@end\n@implementation C\n- (int)value { return 3; }\n+ (int)answer { return 4; }\n@end\n@endnamespace\n@endnamespace\nint A__value(void) { return 2; }\nint main(void) { int (*callback)(void) = &A::value; return callback() + A__value() + [A::B::C answer]; }\n";
    let mut pipeline = Pipeline::new();
    let c = pipeline
        .transpile(source, "symbols.tuzo")
        .expect("transpile");
    assert!(c.contains("N_A$F_value("), "{c}");
    assert!(c.contains("&N_A$F_value"), "{c}");
    assert!(c.contains("A__value("), "{c}");
    assert!(c.contains("N_A$N_B$T_C$IM_value$A_0("), "{c}");
    assert!(c.contains("N_A$N_B$T_C$CM_answer$A_0("), "{c}");
    assert!(
        c.contains("TUZO_CLASS_$_A__B__C"),
        "metadata ABI changed: {c}"
    );
}

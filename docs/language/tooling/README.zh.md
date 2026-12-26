# 工具与延伸阅读

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 工具与延伸阅读

- [VS Code 扩展](../../../.vscode/extensions/tuzo-lang-support)提供语法高亮，并通过 `tuzo-lsp` 提供编辑器功能。用 `cargo build -p tuzo-lsp` 构建语言服务器。内嵌提示在 `tuzo.inlayHints` 下配置：总开关、参数名模式（`none`、`literals`、`all`），以及推断类型、变量类型、成员类型、后缀类型、designator 和块结束标签的独立开关。默认开启推断类型、字面量参数名和块结束标签。精确行为及项目级 `tuzo.inlay.json` 配置见[内嵌提示契约](../../plans/lsp_inlay_hints_contract.md)。
- [源码位置与调试](../../plans/source_locations_debug_lsp_plan.md)介绍生成 C 的 `#line`、源码映射和调试器集成。具体落地状态见架构和路线图。
- [项目示例](../../../examples)包括终端应用、图形界面和沿用 legacy 管线的裸机内核示例。
- [路线图](../../../ROADMAP.md)记录待完成的工作；用 `tuzoc --help` 查看当前命令行选项。

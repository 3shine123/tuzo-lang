# `.tuzomodmap` 语法与模块语义契约

状态：语法与首期语义已冻结并作为实现契约。模块映射中的 `source` 是模块构建输入，不是独立可执行样本；默认 golden runner 不单独运行没有测试入口的映射实现源。

本契约将当前基于 `.tuzom` 源文件内 `@module` / `@import` / `@export` 的模块组织形式，迁移为声明式 `.tuzomodmap`。源码中的 `@import` 保留为导入模块的语法；对象成员上的 `@package`、`@internal` 保持访问标签含义。

## 1. 目标与边界

`.tuzomodmap` 是包和模块的声明式映射文件，负责模块树、接口头文件、实现源文件、模块依赖和重导出。它不取代 Tuzo 源码，也不定义静态库、动态库或平台 framework 的产物格式。

接口仍写在 `.htu`，实现仍写在 `.tuzo`。模块映射把文件归入模块，避免在每个接口或实现文件重复声明模块和包身份。源码通过 `@import GameEngine.Gameplay;` 使用模块。

包访问是编译期源码封装，不是安全边界；它不隐藏链接符号，也不阻止绕过 Tuzo 前端的 C 或其他代码调用生成符号。

## 2. 文件名与语法

映射文件扩展名为 `.tuzomodmap`。它使用 module map 风格的裸关键字、花括号分组和无分号声明。首期语法如下：

```tuzo
package GameEngine {
    module Core {
        header "Core/Object.htu"
        header "Core/Errors.htu"
        source "Core/Object.tuzo"
        export *
    }

    module Gameplay {
        header "Gameplay/Player.htu"
        header "Gameplay/GameSession.htu"
        source "Gameplay/Player.tuzo"
        source "Gameplay/GameSession.tuzo"

        use Core
        export *
    }

    module AI {
        header "AI/AIController.htu"
        source "AI/AIController.tuzo"

        use Core
        use Gameplay
        export *
    }
}
```

声明形式：

```text
package <identifier> { <package-member>* }
module <identifier> { <module-member>* }
header <string>
private header <string>
textual header <string>
umbrella header <string>
exclude header <string>
source <string>
use <module-name>
export *
export <module-name>
```

`package` 和 `module` 名称使用 ASCII 标识符；映射中的相对文件路径以 `.tuzomodmap` 所在目录为基准。路径必须是字符串。声明以换行或结构边界结束，不使用分号。

一个映射文件可含多个 package；一个 package 可含多个 module。模块可以嵌套，完整模块名由包名和各级模块名以 `.` 连接，例如 `GameEngine` 下的 `Gameplay` 是 `GameEngine.Gameplay`。模块名在同一映射环境中必须唯一；重复定义、重复文件归属、未知依赖和循环依赖均为映射错误。

当前不接受旧 `.tuzom` 作为模块映射或回退输入。迁移完成后，模块组织不再使用源码顶部的 `@module`、文件级 `@package` 或模块级 `@export`；它们分别由清单中的 `module`、`package` 和 `export` 取代。源码侧保留 `@import Module.Name;`，以及仅作为对象成员访问标签的 `@package` / `@internal`。旧的 `@export` 不再是模块接口语法；如果源码声明需要导出符号，导出边界由所属模块的 `header` 与清单 `export` 决定。

## 3. 声明语义

- `package Name { ... }` 创建一个包命名空间；包名是显式身份，不从目录、文件名、模块名或导入关系推断。
- `module Name { ... }` 创建一个可按完整点分名称导入的模块。包名和模块名分别标识包与模块；模块不因同属一个包而自动依赖或导入另一个模块。
- `header` 把 `.htu` 纳入模块公开接口。一个模块可列多个 header；这些声明在导入该模块时形成该模块提供的接口。
- `private header` 把头文件归入模块供模块构建使用，但不作为普通导入者可见的公开接口。
- `textual header` 声明按文本包含处理的头文件，不作为独立模块化接口单元；它不改变源码来源，也不授予包含者模块身份。
- `umbrella header` 指定模块聚合入口头文件。首期一个模块最多一个 umbrella header；不得同时把同一路径重复列为普通、private 或 textual header。
- `exclude header` 从 umbrella header/目录的自动头文件发现中排除指定路径；它不取消显式 `header`、`private header` 或 `textual header` 的声明。没有 umbrella 发现来源时，`exclude header` 是错误。
- `source` 将一个 `.tuzo` 实现文件归属到当前模块，是 Tuzo 对 module map 的扩展。它参与所属模块的实现编译输入，不成为导入者的接口，也不由 `export` 公开。显式编译模块中任一 source 时，tuzoc 自动加入同一模块声明的实现 sources，并去重已显式给出的物理文件；不同模块的 sources 不会因共享 map 或 package 而混合，跨模块最终链接由构建目标显式组合。映射 source 是否包含程序入口由构建目标决定，不要求所有 source 都没有 `main`。
- `use Module` 声明当前模块对另一个模块的依赖，使被依赖模块的接口可供当前模块自身分析/编译；它不会让导入当前模块的客户端自动获得该依赖模块的名字。
- `export *` 重导出当前模块 `use` 的所有模块；`export Module` 只重导出指定的 `use` 依赖。两者不决定当前模块自身 header 的公开性；自身公开接口由 `header`、`private header` 等分类决定。重导出保留被导出声明的原始模块和包归属。

`@import GameEngine.Gameplay;` 是 Tuzo 源码中的导入语句，不属于 `.tuzomodmap` 声明。映射中的相对 `use Core` 指向当前包内的 `GameEngine.Core`；跨包依赖使用完整模块名。无法唯一解析的名字必须报错，不按搜索顺序猜测。

模块图不创建或重命名源码符号命名空间。`package` 是模块访问身份，`module` 是导入/接口边界，`export` 是依赖重导出边，三者都不等同于 Tuzo 源码的 `namespace`。命名空间仍由 `.htu` / `.tuzo` 中的 `namespace` 声明控制；导入模块后，声明的原始限定名保持不变。

## 4. 模块、包和访问标签

映射中的 package 身份附着于其所含模块；模块中列出的所有 `source` 和 `header` 都按该模块的归属参与语义分析。一个文件不得同时归属多个模块。仅列为 `textual header` 的文件不取得映射文件所属模块的独立身份。

源码成员访问标签仍保留 `@`：

```objc
@interface Player : Object {
@package
    Object _runtimeContext;

@internal
    int _cachedDamage;
}

@package
- (void)updateRuntimeState;

@internal
- (void)rebuildCache;
@end
```

- `@package` ivar、实例方法和类方法：定义模块内可访问；其他模块只有在所属 package 完全相同（大小写敏感）时可访问。
- `@internal` ivar、实例方法和类方法：同一模块的所有归属源文件可访问；其他模块即使在同一 package 也不可访问。
- `@private`、`@protected`、`@public` 保留对象成员访问契约中的既有类/子类/公开语义。
- 模块内部多 `.tuzo` 文件共享一个模块身份，因此 `@internal` 不是单个实现文件私有。模块实现中匹配接口声明的成员沿用接口声明的访问标签和来源。
- 导入和重导出仅传播可见声明，不改变声明原始模块或包归属，不授予导入方模块内部权限。
- 无映射模块身份的普通 `.tuzo` 单元不因此加入任何 package/module；目录相邻、文件名相似或导入关系都不能赋予权限。

模块可见性与链接可见性是两件事。`header` / `export` 控制模块接口如何被导入；`source` 只登记实现编译输入。模块映射自身不承诺自动链接静态库、动态库或 Apple framework。

## 5. framework 与链接产物

首期不支持 `framework module`、`framework package` 或独立 `framework` 修饰符。Clang 的 `framework` 有 Apple framework 目录布局和头文件定位含义；Tuzo 若没有实现并承诺对应布局、搜索和链接行为，就不接受这个关键字，避免形成虚假的兼容承诺。

静态库、动态库和 Apple framework 是构建/分发产物选择，不由 `package` 推导，也不由模块导入自动决定。未来若 Tuzo 要表达 Apple framework 的特殊布局，可在明确其搜索、打包和链接契约后再扩展；不能仅把该关键字作为无语义装饰加入。

首期同样不纳入 `requires`、`config_macros`、`extern module`、`export_as`、`module *` 和 Clang PCM/module-cache 兼容承诺。它们不是被否定，而是需要独立语义与实现阶段。

## 6. 示例：导入与重导出

```tuzo
package GameEngine {
    module Core {
        header "Core/Object.htu"
        source "Core/Object.tuzo"
        export *
    }

    module Gameplay {
        header "Gameplay/Player.htu"
        source "Gameplay/Player.tuzo"
        use Core
        export *
    }

    module AI {
        header "AI/AIController.htu"
        source "AI/AIController.tuzo"
        use Core
        use Gameplay
        export Gameplay
    }
}
```

`Gameplay` 的自身接口来自 `Gameplay/Player.htu`；`use Core` 供 Gameplay 自身使用，不自动重导出 Core。`AI` 只重导出 Gameplay；它不因 `use Core` 直接把 Core 重导出。源码仍写：

```objc
@import GameEngine.AI;
```

## 7. 图模型与实现不变量

模块图以 `PackageId`、`ModuleId`、源文件归属、模块依赖边和导出边表达映射；声明以稳定 `DeclId` / `DeclarationOrigin` 保留原始模块身份。具体 Rust 类型布局可不同，但不得退化为按拼接顺序解析、按路径推断包权限或把导入声明复制成导入者所有。

- 每个映射路径只解析一次；模块依赖和重导出分开建边，循环按依赖图诊断。
- 每个公开 declaration 经一次导入可达；重导出沿 export 边传递，且保留原始声明来源；不得把 `use` 当作隐式 re-export。
- `.htu` 保留完整布局，继续满足 Tuzo/C 互操作规则；模块映射不把对象类型变成默认 opaque。
- 模块图是 CLI、checker、LSP 和后续编译/链接输入的共同事实来源。LSP 使用同一次前端分析，不另建解析链。
- 多实现文件的构建可由 `source` 清单驱动，但链接顺序、目标和库产物由构建/CLI 规则定义；映射文件不静默产生平台专属链接行为。
- 方法访问级别不改变 selector、vtable 顺序、符号、metadata、`__sig` 或 ABI；包检查是编译期诊断。

## 8. 迁移与验收

迁移是破坏性切换，不保留 `.tuzom` 旧语法 fallback。迁移必须同时覆盖模块发现、导入图、包身份、导出、诊断、LSP、编辑器语法和仓库内 fixtures；不得通过生成临时旧格式来保留双轨。

验收至少包括：

1. `.tuzomodmap` 包、模块、嵌套全名和相对路径解析；拒绝分号语法和未知声明。
2. `header`、`private header`、`textual header`、`umbrella header`、`exclude header` 的分类、重复归属与错误位置。
3. `source` 多文件属于一个模块；实现文件不作为导入接口；模块内 `@internal` 跨 source 可用、模块外不可用。
4. 同包不同模块可访问 `@package`，跨包和无包模块不可访问；包名精确且大小写敏感。
5. `use` 可用于当前模块但不重导出；`export *` 和 `export Module` 精确传递可见接口并保留来源；未知、重复、循环边诊断。
6. 源码 `@import`、Foundation 特例、直接导入/重导出和链接现有行为无回归。
7. LSP diagnostics、completion、signature help、hover 与 CLI 使用同一模块图和访问结论。
8. Rust workspace、默认 TUIR/LLVM 集成套件、multi-TU 和所有受影响专门测试通过；预期失败数须与基线相符。

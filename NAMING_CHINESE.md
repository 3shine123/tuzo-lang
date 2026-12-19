# Tuzo 命名规范（Tuzo Naming Convention）

> 状态：2026-11-10 更新（包含函数 / 方法实现的分段链接符号 ABI）
> Tuzo 是独立语言，语法和命名风格可以借鉴 Objective-C。Tuzo Foundation 使用 `NP`，运行时导出符号使用 `tuzo_`。下表用于说明前缀惯例。Tuzo 自行定义 API 和 ABI，外部 C SDK 标识符沿用其声明中的拼写和 ABI。

---

## 1. 分类体系总览

| 类别 | ObjC 例子 | Tuzo 例子 | 命名规则 |
|---|---|---|---|
| 框架类 | `NSObject`, `NSString` | `NPObject`, `NPString`, `NPArray` | CamelCase + `NP` 前缀 |
| 运行时 C API（基础） | `objc_alloc`, `objc_release` | `tuzo_alloc`, `tuzo_release` | snake_case + `tuzo_` 前缀 |
| 运行时 C API（方法级） | `objc_autoreleasePoolPush` | `tuzo_autoreleasepool_push` | `tuzo_` 前缀 + camelCase 后缀 |
| 运行时元数据变量 | `objc_class` 外部符号 | `TUZO_CLASS_$_X` | 全大写 + `_` / `$_` 分隔 |
| 运行时类型 | `objc_object`, `objc_class` | `struct tuzo_vtable`, `struct tuzo_root` | snake_case + `tuzo_` 前缀 |
| 编译器内部符号 | `__block_impl`, `_cmd` | `__tuzo_byref_X`, `_cmd` | `__` 前缀（编译器保留） |
| Block 展开（gcc/ptuzoble） | `__block_invoke_(...)` | `__tuzo_block_{N}` | `__tuzo_` 前缀 |
| Ivar 私有变量 | `_name`（属性合成） | `_name`（@synthesize） | `_` 单下划线前缀 |

---

## 2. 框架类（CamelCase + NP 前缀）

ObjC 的 `NS`/`CF`/`CG` 前缀 → Tuzo 用 `NP`。

| 当前 | 规范 | 对应 ObjC |
|---|---|---|
| `NPObject` | ✅ | `NSObject` |
| `NPClass` | ✅ | 运行时元类型 |
| `NPString` | ✅ | `NSString` |
| `NPMutableString` | ✅ | `NSMutableString` |
| `NPArray` | ✅ | `NSArray` |
| `NPMutableArray` | ✅ | `NSMutableArray` |
| `NPDictionary` | ✅ | `NSDictionary` |
| `NPMutableDictionary` | ✅ | `NSMutableDictionary` |

> 类名用 `NP` 前缀。新增 Foundation 类型沿用此前缀，具体 API 由 Tuzo 自行设计。

---

## 3. 运行时 C API（`tuzo_` 前缀）

Tuzo 运行时导出符号使用 `tuzo_`。Tuzo 的 selector 构造函数为 `tuzo_sel_register_name`。使用旧拼写 `sel_registerName` 的调用方需要更新并重新编译，桥接头也需要重新生成。libobjc 的同名入口有不同的 ABI。

`tuzo_BOOL` 是 Tuzo 布尔类型的正式名称，源码也接受常用简写 `BOOL`。生成的 C 和运行时头使用 `tuzo_BOOL`，其 C 表示为 `_Bool`。Tuzo 的 `SEL` 和 `id` 在 C 中分别对应 `tuzo_SEL` 和 `tuzo_id_t`（`NPObject *` 的别名），二者都是 Tuzo 运行时类型。

### 3.1 基础内存 / 引用计数（snake_case）

| 符号 | 对应 | 说明 |
|---|---|---|
| `tuzo_alloc` | `objc_alloc` | 分配实例 |
| `tuzo_init` | `objc_init` | 初始化 |
| `tuzo_retain` / `tuzo_release` | `objc_retain`/`objc_release` | RC +/−1 |
| `tuzo_autorelease` | `objc_autorelease` | 池化释放 |
| `tuzo_free` / `tuzo_malloc` | 裸机分配器 | bump allocator |

### 3.2 方法辅助函数、池和元数据

| 符号 | 说明 |
|---|---|
| `tuzo_metaInit` | 初始化类元数据（弱符号） |
| `tuzo_autoreleasepool_push` / `tuzo_autoreleasepool_pop` | 自动释放池 |
| `tuzo_stringFromCstr` | C 串 → `NPString`（codegen 弱发射） |
| `tuzo_isKindOf` | 类型判断（保留 CamelCase，不转 snake） |
| `tuzo_array_create` | `@[...]` 字面量的运行时构造 |
| `tuzo_dictionary_create` | `@{...}` 字面量的运行时构造（交替 key/value varargs） |
| `tuzo_weakRegister` / `tuzo_weakUnregister` / `tuzo_weakClearAll` | 弱引用 |

> **关于 snake 与 Camel 混用**：基础内存/RC 函数沿用早期 snake_case（`tuzo_alloc`…）；后加的、直接对应某条 ObjC 方法语义的函数按 ObjC 方法名 CamelCase（`tuzo_metaInit`、`tuzo_autoreleasepool_push`）。两者都以 `tuzo_` 前缀开头，不冲突。

---

## 4. 运行时类型（snake_case + tuzo_ 前缀）

| 当前 | 说明 |
|---|---|
| `struct tuzo_root` | 隐式根类 |
| `struct tuzo_vtable` | 统一实例 VTable |
| `struct tuzo_X_meta_vtable` | 类（meta）VTable |
| `enum tuzo_vtable_index` | 全局方法索引枚举 |
| `tuzo_autoreleasepool_t` | 自动释放池句柄 |

### 4.1 运行时**内部**实现类型用 `np_` 前缀（重要：命名空间分层）

| 当前 | 说明 |
|---|---|
| `struct np_vtable` / `np_vtable_t` | 运行时内部 vtable（isa + 方法指针数组） |
| `struct np_class` / `np_class_t` | 运行时内部 class |
| `struct np_object` / `np_object_t` | 运行时内部对象头 |
| `np_class_register` / `np_class_create` / `np_object_alloc` … | 内部实现 API |

> **为什么不是 `tuzo_`**：codegen 为每个类生成的实例 VTable 也叫
> `struct tuzo_vtable`，其字段是**具体的方法槽**（`dealloc`、`count`…）；
> 而运行时内部的 `struct np_vtable` 只有 `isa` + 方法指针数组。两者是不同的
> 布局。若内部类型也改成 `tuzo_vtable`，两个结构会撞成同一个名字，生成的 C
> 会报 `field designator does not refer to any field in type 'struct tuzo_vtable'`。
> 因此内部实现类型统一用 `np_`，与 codegen 生成的 `tuzo_` 命名空间隔离。

---

## 5. 类元数据变量（全大写 + `$_` / `_` 分隔）

Tuzo 每个类生成一组全大写的元数据符号，分隔符随后端：

| 后端 | 分隔符 | 例子 |
|---|---|---|
| clang / gcc | `$_` | `TUZO_CLASS_$_NPString` |
| ptuzoble | `_` | `TUZO_CLASS_NPString` |

| 符号 | 例子（NPString） | 说明 |
|---|---|---|
| `TUZO_CLASS_$_X` | `TUZO_CLASS_$_NPString` | 类对象实例 |
| `TUZO_VTABLE_$_X` | `TUZO_VTABLE_$_NPString` | 实例 VTable |
| `TUZO_META_VTABLE_$_X` | `TUZO_META_VTABLE_$_NPString` | 类（meta）VTable |
| `TUZO_GETCLASS_$_X` | `TUZO_GETCLASS_$_NPString` | 返回 `&TUZO_CLASS_$_X` |

> 根类：`TUZO_CLASS_$_tuzo_root`；另有 `TUZO_ROOT_DEFINED` 宏标记根类已定义。

---

## 5.1 函数与方法实现的链接符号 ABI

实现函数链接名使用允许 `$` 的 GNU 标识符扩展，以单个 `$` 连接带类别的段（不包围整段名称）：`N_name` 表示每一级命名空间，`F_name` 表示命名空间自由函数，`CL_name` 表示所属对象类，`ST_tag` 表示值方法所属的结构体，`IM_base` / `CM_base` 分别表示实例方法 / 类方法的 selector 基名。不加 `tuzo_` 前缀。全局 C 函数（包括 `main`）保留原名。

`CL_`（class）替代原来的 `T_`。链接前需重新构建定义或引用对象方法的预编译库和目标文件，并重新生成对应的 C 桥接头。

源码名称（命名空间、函数、类、selector 基名及后续标签）原样保留，包括所有原始下划线。例如 `-[A::B::C hello_world]` 生成 `N_A$N_B$CL_C$IM_hello_world$A_0`。命名空间路径 `A::B` 与单个命名空间 `A__N_B` 现在分别编码为 `N_A$N_B` 与 `N_A__N_B`，两者不同。但不能据此保证全部编码无碰撞：源码 lexer 允许 `$`，含 `$` 的源码名需要额外策略，当前不作保证；泛型名称扁平化也保留既有规则。

每个方法都追加 `A_n`，其中 `n` 为 selector 的总参数数（冒号数）；无参方法也带 `A_0`。第二个及以后的每个参数再按原样保留的 selector 标签追加 `A_label`；后续空标签追加 `A_`。首个参数不另设空段，其标签已经位于 selector 基名中。形参变量名不参与 ABI。

| 源码符号 | C 链接名 |
|---|---|
| 全局函数 `hello` / `main` | `hello` / `main` |
| `TestGeneric::hello` | `N_TestGeneric$F_hello` |
| `A::B::hello` | `N_A$N_B$F_hello` |
| `-[C hello]` | `CL_C$IM_hello$A_0` |
| `+[C hello]` | `CL_C$CM_hello$A_0` |
| `-[C hello:]` | `CL_C$IM_hello$A_1` |
| `-[C hello:add:]` | `CL_C$IM_hello$A_2$A_add` |
| `-[C hello:add:withB:]` | `CL_C$IM_hello$A_3$A_add$A_withB` |
| `+[C hello::]` | `CL_C$CM_hello$A_2$A_` |
| `-[A::B::C hello]` | `N_A$N_B$CL_C$IM_hello$A_0` |
| `+[A::B::C hello]` | `N_A$N_B$CL_C$CM_hello$A_0` |
| `-[C setObject:atIndex:]` | `CL_C$IM_setObject$A_2$A_atIndex` |

实例方法与类方法的参数编码相同，仅 `IM` / `CM` 不同。例如：

```tuzo
- (void)setObject:(id)object atIndex:(int)index;
- (void)setObject:(id)object XX:(int)x atIndex:(int)index;
```

在 `Container` 类中声明时，分别生成 `CL_Container$IM_setObject$A_2$A_atIndex` 和 `CL_Container$IM_setObject$A_3$A_XX$A_atIndex`。重命名 `object`、`x` 或 `index` 不改变链接名。

定义、原型、调用、函数取地址、vtable 中的实现地址，以及桥接头内部的实现声明与调用必须使用同一编码。C 类型名、metadata 名称、selector 常量和 vtable 槽位键继续使用既有规则，包括原有的 `$_`。C 桥接包装名在相同的分段名后追加 `_bridge`（见 §10）；命名空间自由函数的 bridge 自动导出尚未实现。

C 标识符中的 `$` 是 GNU 扩展，不属于严格 ISO C。clangd 可在 `.clangd` 中加入以下配置，精准关闭美元标识符扩展警告：

```yaml
CompileFlags:
  Add: [-Wno-dollar-in-identifier-extension]
```

本次 ABI 变更要求用同一版编译器重建或重新生成 Foundation、应用对象文件、库和桥接头，包括全局类的方法。不能混用不同实现符号 ABI 的产物。metadata 仍遵循 §5。

---

## 6. 选择器常量（`__tuzo_sel_` 前缀）

```
__tuzo_sel_{selector名}   selector 用 `_` 代替 `:` 
__tuzo_sel_init                       → init
__tuzo_sel_stringWithUTF8String_      → stringWithUTF8String:
__tuzo_SELimsort_count_using_       → timsort:count:using:
```

常量本体是 `static const tuzo_SEL`（`.name` + FNV-1a `.hash`）。

---

## 7. Block 展开命名（`__tuzo_` 前缀，gcc/ptuzoble）

| 符号 | 例子 | 说明 |
|---|---|---|
| `__tuzo_block_{N}` | `__tuzo_block_0` | 每个字面量的静态 invoke 函数 |
| `struct __tuzo_block_layout_{N}` | `struct __tuzo_block_layout_0` | 每个字面量的布局 | 
| `struct __tuzo_block_header` | `struct __tuzo_block_header` | 所有展开块共享的头（isa/flags/reserved/invoke） |
| `__tuzo_byref_{变量名}` | `__tuzo_byref_counter` | `__block` 变量包装 struct |

---

## 8. 编译器内部符号（`__` 前缀）

| 当前 | 说明 |
|---|---|
| `__tuzo_sel_NAME` | 选择器常量 |
| `__tuzo_tmp_{N}` | 表达式中临时变量 |
| `__tuzo_pool` | `@autoreleasepool` 池变量 |
| `__tuzo_exception_buf` / `__tuzo_exception_value` | `@try/@catch` 异常状态 |
| `__tuzo_saved` / `__tuzo_state` | 嵌套 try 的 jmp_buf 保存 |
| `_cmd` / `self` | 同 ObjC |

---

## 9. Ivar 命名（`_` 单下划线前缀）

```tuzo
@property int age;
@synthesize age = _age;   // ivar 名为 _age
```

实例方法参数/局部变量**不用**下划线；只有合成 ivar 用 `_` 前缀。

---

## 10. 桥接头命名（`--emit-bridge-header`）

C 桥接包装函数使用 §5.1 的完整分段方法符号，再追加 `_bridge`；不再使用旧的 `tuzo_{类名}_{方法名}` 拼写。

| 用途 | 示例 |
|---|---|
| 方法实现 | `CL_Container$IM_sum$A_2$A_with` |
| 实例方法的 C 调用 | `CL_Container$IM_sum$A_2$A_with_bridge(container, 10, 20)` |
| 类方法的 C 调用 | `CL_Counter$CM_add$A_2$A_to_bridge(10, 20)` |

需要显式初始化时仍调用 `tuzo_metaInit()`。

---

## 11. 不引入的 ObjC 运行时特性（当前 & 未来规划）

当前**不引入**（VTable 编译期固定）：

| ObjC 特性 | 原因 |
|---|---|
| `objc_msgSend` | Tuzo 用 vtable 下标直接派发 |
| `objc_getClass` / `objc_setClass` / `class_addMethod` | 类元数据编译期定死 |
| `objc_setAssociatedObject` / `object_setIvar` | ivar 布局编译期固定 |
| Method Swizzling | VTable 编译期固定，不支持运行时替换 |
| `NSInvocation` / `NSProxy` | 过于动态 |
| `respondsToSelector` / `mirroring` | VTable 索引固定，运行时无动态查找 |

> **未来规划（主静辅动）**：为模组/游戏预留"边界动态"，已出规划文档 `~/Desktop/Tuzo-主静辅动-动态特性规划.md`。届时将**新增**：
> - `tuzo_classNamed(const char *)`（运行时类注册表）
> - `tuzo_respondsToSelector(id, SEL)`
> - `tuzo_performSelector...`（受限签名）
> - `tuzo_overrideMethod(...)`（vtable 槽替换 = 模组覆盖）
> 核心热路径保持静态；不引入 `objc_msgSend` 全量动态派发。

---

## 12. 已解决的历史命名

以下变更**已完成**，不再作为待办：

| 符号 | 旧 → 新 | 状态 |
|---|---|---|
| 隐式根类 | `__tuzo_root` → `tuzo_root` | ✅ 完成（`struct tuzo_root`、`tuzo_root_init` 等） |
| 根类元数据 | `tuzo___tuzo_root_class` → `TUZO_CLASS_$_tuzo_root` | ✅ 完成（随 §5 全大写规范） |
| 元数据变量 | `tuzo_{类}_class` → `TUZO_CLASS_$_X` | ✅ 完成 |
| 类型判断 | `tuzo_isKindOf` 保留 CamelCase（不回退 snake） | ✅ 定案 |

---

## 13. 快速记忆

- **类**：`NP` + CamelCase（`NPArray`）
- **运行时函数**：`tuzo_` + （基础 snake / 方法级 Camel）
- **元数据**：`TUZO_{KIND}_$_名字`
- **实现链接名**：带类别的段以单个 `$` 连接，源码名称原样保留，方法带参数总数 `A_n`（§5.1）
- **编译器符号**：`__tuzo_` 开头
- **ivar**：`_` 单下划线
- **C 侧桥接**：完整分段方法符号 + `_bridge`
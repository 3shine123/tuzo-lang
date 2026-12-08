# ARC、异常与异步

[指南目录](../../language-guide-zh.md) · [English](README.md)

## ARC、Block 与异常

ARC 为对象插入保留和释放操作。用 `@autoreleasepool` 限定自动释放对象的生命周期，用 `@noarc` 在指定作用域内手动管理引用计数。C 的原始内存分配仍按自身规则管理。

Block 用 `^` 编写，可以捕获外层的值。例如 `int (^square)(int) = ^int(int x) { return x * x; };`。逃逸、捕获与 ARC 的交互受后端能力限制。

`@throw expr;` 抛出异常，`@try`、`@catch` 和 `@finally` 用来处理异常。函数或方法尾部的 `throws` 或 `throws(ErrorType *)` 声明异常可以传播到调用方。默认 checked 异常后端在编译时插入检查；生成 C 的 legacy 管线可用 `-eh legacy` 选择 setjmp/longjmp。详见[异常后端说明](../../plans/architecture.md)。

## 异步函数和方法

函数可声明为 `async int compute(int n)`，方法可声明为 `- (async int)compute:(int)n`。签名中的返回类型就是 `await` 得到的值类型。异步函数也可以不挂起而直接完成。调用异步函数时应使用 `await`，或在受支持的场景使用显式任务 API。把 `await` 表达式用作消息实参或接收者时，需要加括号。

```tuzo
async int twice(int n) {
    return n * 2;
}

async int main(void) {
    int result = await twice(21);
    return result != 42;
}
```

Hosted 环境中的 `async int main` 也接受 `(int argc, char **argv)`，保留普通 C 入口 ABI，返回值就是进程退出码。Freestanding 模式不支持异步 `main`。参见[异步语义](../../plans/async_semantics_v1.md)和[架构文档中的入口约定](../../plans/architecture.md)。

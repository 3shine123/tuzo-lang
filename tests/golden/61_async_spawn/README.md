# golden/61 — `+[NPTask spawn:<async block>]`

Stage 3 of `docs/plans/async_semantics_v1.md` (explicit concurrency). Spawn is
the only concurrency entry and the only source of a task handle.

## Semantics pinned here

- `spawn:` requires an `async ^` block; a plain block is a hard rule-4 error
  (`spawn_plain_block-F.tuzo`).
- `tuzo_task_spawn` sets `parent` to the currently running task (identity only —
  cancellation propagation is a later spec) and enqueues the task.
- The returned `NPTask<T> *` is owned by the caller:
  - awaiting a **held** handle is non-consuming and repeatable (cached result);
    release it with `tuzo_task_dispose` after the last await;
  - `await [NPTask spawn:…]` on a **fresh** handle joins and frees it
    (`tuzo_task_await_consume`).
- A failure inside the spawned task is stored on the task and re-armed at the
  awaiting site, so `@try { await … } @catch` sees it. A handle that is never
  awaited keeps the failure unobserved — no implicit scope-exit join exists in
  v1 (unstructured task, Swift `Task {}` model).
- Scope exit never joins or disposes automatically; `tuzo_task_live_count`
  returns to the entry value in this sample after the explicit ownership
  actions (`leak=0`, `live-final=0`).

Expected output: `held=42 42`, `fresh=10`, `failed=-1`, `leak=0`, `joined=7`,
`live-final=0`.

## Out of scope

Cancellation, `whenAll`, task groups, and structured scope-exit joining.

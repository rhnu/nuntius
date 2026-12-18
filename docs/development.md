# 开发与发布

## 工作区

使用 Rust 2024、稳定版 Rust 1.100 或更高版本，以及本机 C 编译器和链接器。SQLx 使用内嵌 SQLite，构建时无需数据库。项目的依赖范围集中在[工作区清单](../Cargo.toml)，提交时一并保留 [Cargo.lock](../Cargo.lock)。

[可执行程序](../apps/bot/src/main.rs)提供普通运行、字体许可和内部公式渲染三种入口。命令在启动时整体注册，开发环境使用独立的 Discord 应用和数据目录。配置与安装方式见[部署指南](deployment.md)。

## Rusteward

本地与 [CI](../.github/workflows/ci.yml) 使用相同版本的 [Rusteward](https://github.com/RhNu/Rusteward)。安装后通过 `cargo dev` 调用。

```sh
rustup component add rustfmt clippy
cargo install --git https://github.com/rhnu/rusteward.git \
  --rev afc7d959920a4c12edc7a72168fdb12d2e2b6001 --locked rusteward
```

在仓库根目录检查工作区。需要自动整理格式时执行 `cargo dev format --locked`。

```sh
cargo check --workspace --locked
cargo dev format --check --diff --locked
cargo dev lint --locked
cargo test --workspace --locked --lib
```

单元测试覆盖独立业务规则、状态转换和错误判定。使用构造输入，不需要登录 Discord、打开数据库或读写运行数据。

## 增加命令

1. 在 [core](../modules/core/src/lib.rs) 定义需要共用的输入类型、限制和错误。业务决策放入 [application](../modules/application/src/lib.rs)，持久化操作放入 [storage](../modules/storage/src/lib.rs)。
2. 在[命令模型](../modules/discord/src/catalog/model.rs)定义参数与子命令，使用同一组派生宏生成注册信息和解析逻辑。将模块、定义和解码操作一起加入[命令目录](../modules/discord/src/catalog.rs)。新增可关闭模块时，更新模块枚举和[配置说明](deployment.md#配置)。
3. 由[分发器](../modules/discord/src/dispatch.rs)统一执行授权与错误处理。普通命令进入[命令处理](../modules/discord/src/commands.rs)，按钮和弹窗进入[会话处理](../modules/discord/src/continuations.rs)。需要等待的操作先请求私密进度提示。弹窗和自动补全必须直接回应。
4. 公开消息通过 [Publisher](../modules/discord/src/publish.rs) 发送。将初始操作与当前交互分开传递，保留去重标识和实际发送凭据。图片进入[共享媒体预算](../modules/media/src/budget.rs)，上传完成后释放。
5. 在处理错误的边界记录一次诊断。为请求添加操作名、耗时和可公开的错误分类。避免格式化含凭据、输入或原始响应的对象。保持对应的[使用说明](usage.md)和[架构说明](architecture.md)同步。

## 本地化

[语言资源](../locales)按语言和用途组织。`commands.ftl` 包含命令与参数，`messages.ftl` 包含交互提示，`errors.ftl` 包含错误和通知，`profile.ftl` 与 `rendering.ftl` 分别服务资料操作和渲染。

同一条消息在各语言中使用相同标识和变量。[i18n](../modules/i18n/src/lib.rs) 用 fluent-static 将资源编译为 Rust 方法。使用当前交互的 `Locale` 选择语言，后台任务使用保存的语言。英文命令标识与选项值保持固定，显示名称和说明单独翻译。新增语言还需更新命令翻译映射、语言选择和字体覆盖。

## 发布

拉取请求和手动运行使用 [CI](../.github/workflows/ci.yml)。推送分支或 `v*` 标签时，[发布工作流](../.github/workflows/publish.yml)先调用相同检查。只有默认分支和版本标签通过检查后才向 GHCR 推送 `linux/amd64` 镜像。

- 每次发布生成 `sha-<完整提交号>` 标签。默认分支还更新 `latest`，版本标签还生成对应版本的镜像标签。
- [Dockerfile](../Dockerfile) 使用 [cargo-chef](https://github.com/LukeMathWalker/cargo-chef) 分开构建依赖和应用。Buildx 在 GitHub Actions 缓存构建层。运行镜像只携带可执行程序、系统证书和降权入口所需的环境。
- 默认分支和版本标签的发布任务[串行排队](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)，避免清理时误删正在上传的镜像。只有默认分支更新 `latest` 后才触发可选的 [webhook 自动部署](deployment.md#webhook-自动部署)和镜像清理。部署请求失败时仍会清理。
- [GHCR Cleanup](https://github.com/dataaxiom/ghcr-cleanup-action/tree/v1.3.0) 清理旧的 `sha-*` 镜像和无标签镜像，保留本次构建、`latest`、所有 `v*` 版本及其引用的平台镜像和构建证明。需要仓库对该包具有 [Admin 权限](https://docs.github.com/en/packages/learn-github-packages/deleting-and-restoring-a-package#required-permissions-to-delete-or-restore-a-package)，由工作流首次发布的包默认授予此权限。

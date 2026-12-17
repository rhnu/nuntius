# 部署

Nuntius 面向个人或小范围白名单，使用一个进程、一份本地 SQLite 数据和一个 Discord 应用。请使用独立的数据目录。启动时会整体替换该应用的全局命令，不能与另一套命令注册程序或另一个 Nuntius 实例同时运行。

## Discord 应用

1. 在 [Discord Developer Portal](https://discord.com/developers/applications) 创建应用并取得 Bot Token。`DISCORD_TOKEN` 使用原始令牌，无需 `Bot ` 前缀。
2. 在 Installation 启用 **User Install**，添加 `applications.commands`，通过安装链接把应用添加到个人账号。每位要在私信或群聊里操作的用户都应自行安装。
3. 默认开启 `profile`，还需在应用设置中启用 **Guild Install**。需要原生回复或服务器资料拟态时，将 Bot 通过 `bot` 和 `applications.commands` 安装到相应服务器。仅使用个人安装时可以禁用 `profile` 并省略 Guild Install。
4. 保持 **Interactions Endpoint URL** 为空。应用通过 Gateway 收取交互，无需开放公网端口，也无需特权 Gateway Intents。用户发起交互仍需具备所在频道的命令使用权限。

命令声明的安装方式必须由应用启用。安装与回调要求见 Discord 的[命令安装上下文](https://docs.discord.com/developers/interactions/application-commands#installation-context)和[接收交互](https://docs.discord.com/developers/interactions/receiving-and-responding)。

### 权限

原生回复需要 Bot 能查看频道、读取消息历史和发送消息，线程还需相应的线程发送权限，附带图片时需要上传附件权限。语音频道的文字聊天还会检查连接权限。参见 [Discord 权限](https://docs.discord.com/developers/topics/permissions)。

只有个人安装时，公开发送取决于服务器是否允许外部应用公开发布。消息菜单仅在操作者自己的个人安装授权下支持私信与群聊。`/mimic` 额外要求操作者是应用所有者，团队应用则要求团队所有者。白名单不会自动授予 Bot 服务器权限。

## 配置

从仓库根目录复制配置，生成独立的 32 字节随机密钥。

```sh
umask 077
cp .env.example .env
openssl rand -hex 32
```

把生成的 64 位十六进制字符串写入 `TOKEN_ENCRYPTION_KEY`，再填写令牌和白名单。系统环境变量优先于当前工作目录的 `.env`。配置只在进程启动时读取。不要提交凭据、运行数据或镜像仓库密码。

| 变量 | 默认或约束 |
| --- | --- |
| `DISCORD_TOKEN` | 必填，原始 Bot Token |
| `ALLOWED_USER_IDS` | 必填，非零数字 ID，多个用英文逗号分隔 |
| `TOKEN_ENCRYPTION_KEY` | 必填，64 位十六进制。用于加密交互令牌，长期保存 |
| `DATABASE_URL` | `sqlite://data/nuntius.db`，仅支持持久化文件路径 |
| `PROFILE_BACKUP_DIR` | `data/profiles`，存放每个 Bot 首次修改全局资料前的备份 |
| `DEFAULT_LOCALE` | `zh-CN`，可选 `zh-TW` 或 `en` |
| `DISABLED_COMMAND_MODULES` | 默认为空，逗号分隔。未知名称会导致启动失败 |
| `RUST_LOG` | `nuntius=info`，可按模块调整，如 `nuntius=info,nuntius_discord::jobs=debug` |
| `LOG_FORMAT` | `text` 或 `json`，默认 `text` |
| `MEDIA_CONCURRENCY` | 1 至 2，默认 2。下载、渲染、上传和资料操作共享 |
| `MEDIA_BUDGET_MIB` | 1 至 128，默认 128。限制受管理的媒体缓冲区 |
| `PREVIEW_BUDGET_MIB` | 1 至 32，默认 32。预览同时占用媒体预算 |
| `LATEX_CONCURRENCY`、`TAROT_CONCURRENCY` | 各 1 至 2，默认各 2，仍受共享并发上限约束 |
| `NUNTIUS_IMAGE` | 仅 Compose 使用，默认 `nuntius:local`。部署发布版时填完整镜像名 |

模块名为 `speak`、`latex`、`tarot`、`hype`、`settings`、`replies` 和 `profile`。例如 `DISABLED_COMMAND_MODULES=profile,tarot`。其中 `replies` 包含管理命令及两个消息菜单。关闭模块会移除入口并拒绝客户端缓存中的旧请求，已有删除任务继续执行，个人设置和回复内容保留。关闭 `settings` 时其他功能仍使用已保存的偏好。

## Docker Compose

### 从当前代码构建

```sh
docker compose up --build -d
```

### 使用 GHCR 镜像

将 `NUNTIUS_IMAGE` 改为 `ghcr.io/<小写所有者>/<小写仓库>:latest` 或固定版本。私有包需要先按 [GHCR 认证说明](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry#authenticating-to-the-container-registry) 登录并取得读包权限。发布镜像支持 `linux/amd64`。

```sh
docker compose pull
docker compose up --no-build -d
```

[Compose](../compose.yaml) 默认启用 init、1 GiB 容器限制和 30 秒停机宽限。入口脚本整理 `/app/data` 内文件与目录的归属及访问权限，随后以 UID/GID `10001:10001` 执行 Bot。只把专用目录挂载在这里，不要把包含其他服务数据的目录或符号链接用作卷根。若指定非 root 用户，请预先为该用户提供可读写的数据卷。公式服务需要可写的临时目录。

### 本机运行

准备 [Rust 工具链](development.md)和本机 C 编译器，从仓库根目录运行 `cargo run --locked --release --bin nuntius`。公式和塔罗所需字体、语言资源和牌面已经内嵌。`--font-license` 可单独显示字体许可，不依赖 Discord 配置。

## 数据与恢复

- 使用支持 SQLite 文件锁和 [WAL](https://www.sqlite.org/wal.html) 的本地卷。不要把两个运行实例指向同一文件。新库会自动建表，已有的其他项目数据库不会被导入。
- 数据卷包括偏好、快捷回复、发送记录、到期任务及全局资料备份。仅交互令牌单独加密。快捷回复和资料备份包含用户数据，需保护整个卷的访问权限。
- 备份时先停机再复制整个数据目录，包含可能存在的 `-wal`、`-shm` 文件。密钥另行保管。恢复时使用对应的数据卷和原密钥。丢失或替换密钥会让尚未完成的交互删除凭据无法解密。
- 重启后恢复到期任务并清理旧私密提示。正在显示的菜单和预览不会恢复。没有收到明确结果的发送不会自动重发。交互令牌约 15 分钟有效，长时间停机可能导致回收失败。
- 公开删除最终失败、登记失败且未能撤回，或原错误提示无法送达时，应用会尝试私信提醒仍在白名单内的发起者。Discord 隐私设置和共同服务器关系可能限制送达。

## 发布后的可选通知

[发布工作流](../.github/workflows/publish.yml)在镜像推送成功后检查四项仓库 Secrets。全部配置才会执行 [OliveTin 通知脚本](../.github/scripts/trigger-deployment.sh)。

| Secret | 用途 |
| --- | --- |
| `WEBHOOK_URL` | 使用 HTTPS 的 OliveTin webhook 地址 |
| `WEBHOOK_TOKEN` | Bearer 认证令牌 |
| `CF_ACCESS_CLIENT_ID`、`CF_ACCESS_CLIENT_SECRET` | Cloudflare Access 服务令牌的两项请求头 |

请求携带 `X-Deploy: nuntius` 和 `X-Request-Id`。JSON 包含 `target`、`repository`、`ref`、`sha`、`image` 和 `request_id`，其中 `image` 指向当前完整提交号的镜像。脚本只接受 HTTP 200 和正文 `OK`，不跟随重定向。对临时网络错误最多重试两次，接收端应允许相同请求 ID 重复出现。端点返回成功只表示收到请求，实际动作由接收方控制。

# Nuntius

个人部署的 Discord 消息机器人。用斜杠命令发送文字、图片、公式和塔罗牌阵，分享 X 帖子，或从消息菜单填写回复、选择个人快捷回复。发送报告与操作提示仅自己可见。

| 入口 | 用途 |
| --- | --- |
| `/speak` | 发送文字、附件与图片直链，支持引用当前频道消息 |
| `/latex` | 私密预览公式，确认后公开发送同一张 PNG |
| `/tarot draw` | 从 78 张韦特牌中抽牌，分享牌阵图和牌面列表 |
| `/hype` | 生成 FixupX 链接，可选评语、翻译和遮罩 |
| `/settings translation`、`/settings ttl` | 查看或保存个人偏好 |
| `/replies add/edit/remove/list` | 管理快捷回复，支持名称补全和分页 |
| 消息菜单“回复”“快速回复” | 在服务器、私信和群聊中回复选中的消息 |
| `/mimic copy/restore` | 由应用所有者修改或还原机器人的显示资料 |

## 部署

使用一个 Discord 应用、一个进程和一个持久化数据卷。先按[部署指南](docs/deployment.md)开启安装方式并设置凭据，使用全新的数据库和资料目录。

```sh
cp .env.example .env
# 在 .env 填入 DISCORD_TOKEN、ALLOWED_USER_IDS、TOKEN_ENCRYPTION_KEY
docker compose up --build -d
```

公共消息默认在 5 分钟后删除。`/settings ttl duration:0` 将个人默认值改为保留，单次命令的 `ttl` 可以覆盖该设置。删除需要有效的交互令牌或频道权限，长时间离线时无法保证按时删除。

## 进一步阅读

- [使用说明](docs/usage.md)涵盖参数、可见范围和回复行为。
- [部署指南](docs/deployment.md)说明 Discord 安装、配置、持久化与可选的 webhook 自动部署。
- [架构](docs/architecture.md)介绍交互、发送、后台任务和资源限制。
- [开发与发布](docs/development.md)说明工作区、Rusteward、语言资源和 GitHub Actions。
- [字体](assets/fonts/README.md)和[塔罗素材](assets/tarot/README.md)随程序内嵌。牌面上游未注明授权，公开分发前需核实。

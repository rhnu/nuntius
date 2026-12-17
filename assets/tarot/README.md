# 韦特牌组

[牌面](waite/)包含 78 张 324 × 540 的 PNG，沿用 [meow-cast 中的韦特牌组](https://github.com/rhnu/meow-cast/tree/e2b61e4f862cea1430e048cd4bf35a8d67dc956f/assets/tarot/waite)，其上游是 [uni-bot](https://github.com/rhnu/uni-bot/tree/956fc80354c9b60cd1618e73457835ab5ebf97b6/assets)。上游未注明牌面原始来源及许可证，公开分发这些图片或内嵌图片的二进制文件前需核实授权。

[牌组定义](../../modules/media/src/tarot/deck.rs)将英文牌名与牌面绑定。[牌阵配置](spreads.json)定义画布、牌位标识、尺寸和叠放顺序。牌阵名称和牌位标签使用[语言资源](../../locales/)，牌阵图和牌面列表共用同一次抽牌的译文。[标签字体](../fonts/README.md)使用 Noto Sans SC。

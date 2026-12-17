# 内嵌中文字体

## Noto Serif SC

[公式渲染服务](../../modules/media/src/latex.rs)将内嵌的 `NotoSerifSC.ttf` 写入临时文件。RaTeX 通过文件路径加载字体，因此启用公式功能时需要可写的临时目录。服务和子进程共用一份临时文件，最后一个使用者退出后释放。

字体来自 [google/fonts 中的 Noto Serif SC](https://github.com/google/fonts/tree/8b0a1d0f5983c89bc2b93f1b5fb55f9e252744b5/ofl/notoserifsc)，原文件名为 `NotoSerifSC[wght].ttf`。文件内容未修改，大小为 25,125,512 字节，SHA-256 为 `050080d9255a86808f2945bffac582b31ef32bc36411ce29563b4961670c66f9`。

## Noto Sans SC

[塔罗牌阵渲染服务](../../modules/media/src/tarot.rs)直接从内嵌的 `NotoSansSC.ttf` 读取中英文牌位标签所需的字形。

字体来自 [uni-bot 的 NotoSansSC-VF.ttf](https://github.com/RhNu/uni-bot/blob/956fc80354c9b60cd1618e73457835ab5ebf97b6/assets/NotoSansSC-VF.ttf)。文件内容未修改，大小为 17,773,244 字节，SHA-256 为 `763146584cf0710223441356b4395e279021b0806c196614377a7a0174ae074a`。

## 授权

两种字体均采用 SIL Open Font License 1.1。可查看 [Serif 许可](OFL.txt)和 [Sans 许可](NotoSansSC-OFL.txt)，或运行 `nuntius --font-license` 阅读内嵌的原文。

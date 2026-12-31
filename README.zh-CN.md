# Arcgentic

<p align="center">
  <img src="https://raw.githubusercontent.com/Arch1eSUN/Arcgentic/main/assets/arcgentic-logo.png" alt="Arcgentic logo" width="168">
</p>

> **一个会话当主控：把工作拆成工单，派给你看得见的 Codex 和 Claude 会话，
> 只合并通过了项目门禁、并且主控自己读过的改动。**

**English -> [README.md](https://github.com/Arch1eSUN/Arcgentic/blob/main/README.md)**

[![license](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Arch1eSUN/Arcgentic/blob/main/LICENSE)
[![PyPI](https://img.shields.io/pypi/v/arcgentic.svg)](https://pypi.org/project/arcgentic/)
[![npm](https://img.shields.io/npm/v/arcgentic.svg)](https://www.npmjs.com/package/arcgentic)

你在 Claude 里定好了方案，后端想交给 Codex，界面留给 Claude，最后还得有人检查两边。没有工具的话，
你得在两个应用之间来回搬提示词和结果，而「做完了」只是某个助手自己说的。

用 Arcgentic，你定方案的那个会话就是主控：

```text
你和主控定下方案
-> 主控写工单：做什么、不做什么、能改哪些文件、怎么验收
-> 每张工单在 ChatGPT 或 Claude 桌面端开成一个普通会话
-> 你可以看着它做，可以插话，也可以叫停
-> arcgentic 提交改动，并在这个提交上跑项目的门禁
-> 主控读改动，验收，或者写明原因退回
-> 通过的工单逐个合并；基线变了，门禁会重跑
```

## 两个应用之间的桥

Codex 会话在 ChatGPT 应用里，Claude 会话在 Claude 应用里，两边互相够不着。Arcgentic 在中间传递工单、答复和结果。
Claude 会话能当主控，Codex 会话也能，两边都可以把工单派给对方，也可以派给自己这边。

![桥的两头是 Claude 会话和 Codex 会话：工单过去，结果回来](https://raw.githubusercontent.com/Arch1eSUN/Arcgentic/main/assets/bridge.png)

| 过桥的东西 | 送到 Codex 时 | 送到 Claude 时 |
| --- | --- | --- |
| 新工单 | 会话自动打开并开始干活 | 消息预填好，你按一次发送 |
| 退回意见或答复 | 接着原来的对话继续做，之前的内容都还在 | 一样 |
| 交回主控的结果 | 作为一条消息送进主控的会话 | 主控的等待命令结束，主控随之被唤醒 |

不用手动复制，中间也没有服务器和 API key。Arcgentic 用的是两个应用本来就有的链接和本地接口，
再读取它们存在你 Mac 上的会话记录。

## 它守住的几件事

- **每个会话你都看得见。** 不会在后台偷偷跑 `codex exec` 或 `claude -p`。Codex 会话会归到同一个文件夹对应的
  Codex 项目下。
- **退出码由程序给出。** 干活的会话不提交，也不替自己报测试结果。门禁跑在将要合并的那个提交上。
- **每张工单有自己的 Git worktree 和自己的文件。** 两张工单可能改到同一个文件，或者占了同一个迁移编号，
  派出前就会被拦下。
- **重的检查会排队。** 用同一把锁的门禁，在这台 Mac 上不会同时跑，不管是哪个项目、哪个会话启动的。
- **从不推送。** 合并只在本地，发布由你决定。
- **不调用付费 API。** 所有思考都在你已经付费的 Codex 和 Claude 会话里完成。

## 需要什么

- macOS，Apple 芯片或 Intel 都可以
- 一个 Git 仓库
- 带 Codex 的 ChatGPT 桌面端、Claude 桌面端，或者两个都有

其他系统可以继续用 2.x：`pipx install 'arcgentic<3'`。

## 安装

**1. 装程序。** 用 pipx：

```bash
pipx install arcgentic
```

或者用 npm：

```bash
npm install -g arcgentic
```

两种装法装的是同一个程序。

**2. 装 skill。** 它们教会话怎么当主控、怎么干活、怎么审查、怎么收尾。Claude Code 里：

```bash
claude plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
claude plugin install arcgentic@arc-studio
```

Codex 里：

```bash
codex plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
codex plugin add arcgentic@arc-studio
```

**3. 写下项目的检查。** 在仓库根目录放一个 `arcgentic.toml` 并提交：

```toml
tickets_dir = "docs/tickets"
lang = "zh"

[gates.test]
run = "npm test"
lock = "tests"
```

`arcgentic surface` 会列出项目已有的检查，也可以让主控替你起草这个文件。

**4. 检查路线。** 它会告诉你哪些能用、还差什么：

```bash
arcgentic doctor
```

## 开始用

在项目里打开一个会话，说：

```text
用 Arcgentic 当主控：把工作拆成工单派出去。
```

主控接下来做的每一步，你也都能自己用命令做：

```text
arcgentic ticket new "加导出接口" --to codex
arcgentic ticket check T-001
arcgentic dispatch T-001
arcgentic wait T-001
arcgentic collect T-001
arcgentic accept T-001
arcgentic merge T-001
```

**模型由你选。** 主控拆工单时会列出每张用什么模型、什么推理强度，你说一句话就能改，派给 Codex 和派给 Claude 都一样。
做到一半发现比预想的难，也可以换更强的模型接着做。`arcgentic models` 会列出能选哪些。

**会话名可以按你自己的规则来。** 如果你习惯给会话统一命名，比如日期、编号加类型，把规则写进一个小文件，
工单开出的会话都会照着起名。写法见[设置步骤](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/leading.md#setup-once-per-project)（英文）。

[主控手册](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/leading.md)（英文）完整走一遍一张工单，
列出全部命令，以及出问题时怎么办。
[工单和 arcgentic.toml](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/tickets.md)（英文）说明这两种文件的写法。

## 哪些事还得你来

- **新的 Claude 会话要你先选好模型，再按一次发送。** Arcgentic 能预填消息，但不能替你选，也不能替你发。
  同一张工单后面几轮会自动送到。
- **被你停掉的 Codex 会话要按 Resume，** 之后它才会接收新消息。
- **拿主意。** 工单卡住、需要你做选择，或者要第三次退回时，主控会来问你。Codex 主控停下来等你时，
  Mac 会弹一条系统通知。

## 什么时候不值得用

每个新会话都要先花几万 token 读上下文。几分钟就能做完的改动，直接在当前会话里做。

## 已知的限制

- **派给 Codex 的路线用到了 ChatGPT 应用里没有公开说明的接口，** 应用更新后可能失效。
  `arcgentic doctor --live` 会用一次很小的 Codex 调用检查整条路线。如果断了，`dispatch --by-hand` 会预填好会话，由你按发送。
- **3.x 还很新。** 它是用自己的工单做出来的，之后又在另一个更大的项目里用过：Claude 派给 Codex、Codex 派给 Claude、
  并行、审查、退回修改都跑过。但还没在很多别的项目里用过。
- **干活的 Codex 会话只能写自己的工作目录和系统临时目录，** 但能读这台 Mac 上的其他文件。干活的 Claude 会话用的是你在应用里
  选的权限模式，Arcgentic 设置不了。

## 从 2.x 过来

五个固定角色没有了，改由工单写明谁做什么。项目里如果有没做完的 2.x 轮次，运行：

```bash
arcgentic migrate
```

它把这一轮转成工单草稿，把原来的检查转成门禁，说明哪些没法搬过来，并且不改动你的 2.x 文件。
旧命令会提示该换成什么。完整对照见[发布说明](https://github.com/Arch1eSUN/Arcgentic/blob/main/docs/releases/v3.0.0.md)（英文）。

## 反馈

[提一个 issue](https://github.com/Arch1eSUN/Arcgentic/issues)，写明你让它做什么、卡在哪一步，并附上 `arcgentic doctor` 的输出。

## 许可证

[MIT](https://github.com/Arch1eSUN/Arcgentic/blob/main/LICENSE) - Copyright (c) 2026 Arc Studio

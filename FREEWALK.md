# CC 自由溜达版（cat-freewalk）

基于 [`enorsona/cat-cursor`](https://github.com/enorsona/cat-cursor) 的独立行为分支：保留原版全部渲染与动作，把「跟随鼠标」改为「桌面上自主溜达的活宠物」。**外观完全不变**——仍是内置 `builtin:black` 程序化黑猫（Rust + WGSL 椭球深度场实时渲染），本分支只改行为层。

## 快速开始

```bash
cargo build --release
cp config.example.toml config.toml
# 确认 [cat.roam] enabled = true，[skin] active = "builtin:black"
./target/release/cat-cursor --config config.toml
```

macOS 上首次运行需授予辅助功能权限（用于全局输入监听）。运行日志可加 `CC_LOG_POS=1 CC_LOG_WINDOWS=1` 查看位置与窗口感知。

## 对话入口（WorkBuddy 对话框 = 宠物的对话框）

把 **WorkBuddy 固定对话框**当作这只自由溜达黑猫的对话窗口：用户在这里说话，猫不发声，只以头顶文字气泡回一句短话（沿用既有 `CatAction`，外观与骨骼零改动）。入口与核心解耦（端口—适配器），未来换唤醒词 / 本地 ASR / 快捷键只需改 `companion/settings.toml` 的 `input_adapter` 或新增 adapter，宠物端一行不改。

- 契约：`companion/contract.py`（`Utterance` / `Reply`，`Intent` 仅映射到既有动作）、`companion/bridge.py`（`~/.workbuddy-ai/cat-freewalk/{inbox,outbox}.jsonl`、`state.json` 记录 bond/turns，单调 seq + 原子写）。
- 宠物端：`crates/cat-app/src/bridge.rs` 轮询 `outbox.jsonl` → `companion.rs` 维持气泡 5.2s + 0.7s 淡出、intent→`GlobalInput`、头顶位置随实测剪影高度平滑跟随 → `bubble.rs`（fontdue CJK 栅格化，64 字上限、避头尾标点、按字形基线排版）→ `cat-render` 独立气泡纹理通道。托盘有「头顶气泡」开关；`CC_LOG_BUBBLE=1` 可打印每帧气泡坐标。
- 从对话框让猫开口（WorkBuddy 自身即大脑，免本地模型与密钥）：

```bash
python3 companion/context.py --heard "今天好累啊"   # 回复前看：关系阶段 + 记忆 + 最近对话 + 字数/语气
python3 companion/say.py "主人，我在呢喵～" --heard "在吗"  # 推气泡并记一轮对话（含每日加成）
python3 companion/say.py "晚安喵" --intent sleepy    # 指定动作
python3 companion/bond.py                            # 当前关系阶段与亲密度进度
python3 companion/memory.py add "主人喜欢喝冰美式" --kind preference --tags 咖啡
python3 companion/memory.py recall "好累"            # 按相关度召回记忆
python3 companion/care.py                            # 现在适合主动开口吗（时机/原因/建议）
python3 companion/care.py --sent --kind miss         # 记录刚发过主动关心（进入冷却）
python3 companion/run.py --self-test                 # 校验入口可替换
python3 -m unittest discover -s companion -p "test_*.py"   # 灵魂层测试
```

- **灵魂与记忆（纯标准库、与入口无关）**：
  - `companion/persona/SOUL.md`：小黑猫的灵魂卡——底色（温和·黏人·带点小傲娇）、说话方式、猫的智慧、各关系阶段的语气、记忆习惯与示例。
  - `companion/bond.py`：由 `state.json` 的 bond/turns 推出五个关系阶段（初识 0–0.15 / 好奇 0.15–0.6 / 熟络 0.6–1.5 / 亲近 1.5–3.0 / 黏人 3.0–10），每阶段给出气泡字数上限（24/32/44/56/64）、语气提示与主动度；每日初见 +0.04、久别（2–6 天）+0.06、一周以上重逢 +0.08，首次见面 +0.05。
  - `companion/memory.py`：`memories.jsonl` 长期记忆（fact / preference / event / mood / promise / cat），去重合并、重要度 + 14 天半衰期的词法召回（CJK 双字 + 单字 + 英文词 + 标签），上限 400 条且永不裁剪 `pinned`。
  - `companion/turns.py`：`turns.jsonl` 对话日志（heard / said / intent / bond_after / stage），用于相处天数、今日次数与「最近聊过」。
  - `companion/context.py`：把以上合成一份情境简报，回复前读它即可。
  - `companion/care.py`：主动关心的时机判断——深夜（22:30–00:30，需主动度 ≥ 0.2）、清晨（7:30–11:00 当天还没聊过）、饭点（11:30–13:30 / 17:30–19:30，需熟络以上）、久未见（阈值随亲密度从约 4.6 小时缩到约 1.6 小时）；00:30–07:30 静默，两次主动之间按主动度冷却 2.2–3.8 小时，记录在 `care_state.json`。它只给提示，不直接发气泡。
- 已配好用户级 Skill `cc-pet-dialog`（仓库副本 `companion/skill/cc-pet-dialog/SKILL.md`）：在这个对话框直接对猫说话时，先读 `context.py` 简报，以猫咪口吻回一句并调用 `companion/say.py --heard` 推气泡，值得记的事用 `companion/memory.py add` 记下；被定时任务唤起时按 `care.py` 的时机提示主动关心。
- 多猫同屏：`config-fagao.toml` 是白猫「发糕」（已安装皮肤 `nuomi`）的独立配置，`[companion] enabled = false` 让它只溜达、不抢小黑的气泡；工作区根目录 `CC 发糕.app` 双击即可放出第二只，小黑（`CC 自由溜達（工作區新版）.app`）不受影响。

## 核心行为

### 底层通用规则
- **移动与路径**：识别所有窗口边框、菜单栏 / Dock、屏幕边缘为障碍，自主规划漫游路线；提前减速避让、沿窗口侧边底边缓步、在窗口缝隙迂回；窗口被拖动 / 缩放时实时重算路径；被窗口挤压时后撤；拥挤桌面优先走外围环线。
- **三档步速**：慢速闲逛（Stroll）、好奇小跑（Trot）、受惊快步（Startle），均低于 Run 阈值，不会高速抖动。
- **动画过渡**：动作切换先转头再转身（`HEAD_LEAD_SECS = 0.22`），带停顿与站姿调整；单一动作重复数次后自动轮换，摆动轻柔。
- **注意力优先级**（高 → 低）：消息弹窗 7 > 视频 6 > 鼠标 5 > 音乐 / 游戏 4 > 文档 3 > 网页 2 > 空白 1。同一时刻只专注一个刺激，单次 3–12 秒后倦怠分心，随后继续观看或离开。

### 窗口细分交互
| 窗口类型 | 行为 |
| --- | --- |
| 视频播放 | 走到侧边 / 下方背对用户面向视频，蹲坐 / 扒窗沿 / 歪头坐，姿态轮换；全屏视频走到底部居中不遮挡画面；多视频轮流注视、优先有声 |
| 视频暂停 / 结束 | 停止跟随、歪头疑惑，静止数秒后失去兴趣；结束短暂观望后离开 |
| 文档 / 代码 | 走到窗口底部趴下陪伴，偶尔抬眼；长时间无输入犯困点头，快速打字时清醒注视 |
| 购物网页 | 扒住窗口边缘探头张望、左右转头浏览 |
| 音乐播放 | 站在旁边随节拍点头轻晃，切歌短暂停顿适应，停止后离开 |
| 消息弹窗 | 转头小跑过去探头，连续弹出来回扭头，久不点击踱步离开 |
| 游戏 | 外侧蹲守紧盯，挂机时在一旁打盹 |
| 空白页 / 文件夹 | 短暂来回查看，很快失去兴趣 |

### 鼠标交互
- 缓慢靠近：转头打量、凑近嗅探
- 快速拖动：好奇小跑追逐，停下后驻足观察
- 长期静止：主动上前串门查看，随后离开
- 划过宠物：轻柔躲闪
- **点击桌面**：原地停步、转头看向鼠标位置歪头好奇 1.6–2.6 秒，不跑过去、不拍地、不生成涟漪，随后继续散步
- 拖动窗口：避让移动窗口的优先级高于追踪鼠标

### 窗口事件
新窗口弹出受惊后退谨慎观察；最小化到原位置来回搜寻后离开；关闭注视消失位置片刻；置顶窗口更易吸引注意；全屏走到屏幕底部居中观看。

### 空闲随机行为
缓步巡逻四处张望、舔毛梳理、伸懒腰、挠耳朵脸颊、发呆、打哈欠、空白角落蜷起浅眠（鼠标靠近惊醒）、原地小转圈、走到屏幕边缘眺望、抖身体放松。

### 硬性禁止
不穿墙 / 不穿透任务栏、不无规律高频抖动、不无限循环单一动作、不同时响应多个高优先级事件、不瞬移、不遮挡视频与编辑区核心内容、不一直粘着鼠标。

## 实现要点

| 文件 | 作用 |
| --- | --- |
| `crates/cat-core/src/attention.rs` | `RoamPace` 三档步速、`Stimulus`、`WatchStance` 13 种观看姿态、`WindowEvent` |
| `crates/cat-core/src/obstacles.rs` | 窗口分类与优先级、`WindowFlags`、`WindowObstacle`、观看位几何算法 |
| `crates/cat-core/src/roam.rs` | 漫游设置、随机状态、步速上限 |
| `crates/cat-core/src/controller.rs` | 注意力状态机、姿态轮换、窗口事件、鼠标交互、点击转头好奇 |
| `crates/cat-app/src/platform/win_mac/macos_windows.rs` | CoreGraphics 窗口枚举、过滤、窗口 diff 事件 |
| `crates/cat-app/src/bridge.rs` / `companion.rs` / `bubble.rs` | 本地桥轮询、气泡生命周期与意图映射、CJK 气泡栅格化 |
| `companion/` | 可替换对话入口（adapter）、契约、文件桥、`say.py` 宠物发言 CLI；灵魂与记忆层（`persona/SOUL.md`、`bond.py`、`memory.py`、`turns.py`、`context.py`、`care.py`） |

测试：`cargo test --workspace`（`cat-core` 137 项、全工作区 299 项通过）。

## 与上游的关系

上游 `enorsona/cat-cursor` 保持原样；本仓库是其自由溜达行为分支，仅新增 / 修改行为层与 macOS 窗口感知，未改动 `cat-render` 的宠物外形与动作骨骼。原版 LICENSE（MIT）保留。

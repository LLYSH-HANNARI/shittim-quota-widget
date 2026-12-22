# 什亭额度挂件 v2.0 (Shittim Quota Widget)

独立可拓展的 **Antigravity / Codex (ChatGPT) / DeepSeek Harness** 三端协同阿罗娜（A.R.O.N.A）/ 普拉娜（P.L.A.N.A）透明额度挂件（独立 Electron 桌面应用 + 极轻 Rust 守望与热更新引擎）。

> [!IMPORTANT]
> **安全与隐私红线声明**
> - **绝不触碰 OAuth 凭据**：不读取、不解析、不存储任何 Google OAuth Token、Cookie、`~/.codex/auth.json`、`~/.dsh/.credentials.yaml` 或任何登录凭据。
> - **绝不拦截或伪造外网请求**：不向模型服务商发额度探测请求，不篡改请求头（除插件自身可选的 GitHub Releases 更新检查外无任何外部联网）。
> - **绝不保存对话正文**：本机三端用量账本仅只读扫描 Antigravity `transcript_full.jsonl`、Codex `rollout-*.jsonl` 与 DeepSeek Harness `session.v4.jsonl.zstd` 中的纯数值字段（输入/缓存/输出 token、`rate_limits` 与步骤状态）。
> - **默认纯净只读**：默认仅扫描本地纯数值日志；如需查看 Antigravity 各模型剩余比例，可在控制面板中由用户显式开启「本机随行服务自动刷新」（仅走 `127.0.0.1` 回环，不可用时自动平滑回退）。

## 核心特性（v2.0）

- **独立 Electron 进程 + 双层热更新（彻底摆脱 ASAR 注入）**：
  - 采用独立 Electron 壳（带 `requestSingleInstanceLock` 单实例锁与 Crash Guard）+ Rust 更新/守望引擎，**不惧三端官方更新覆盖**；
  - 日常更新仅拉取约 5MB 的 `runtime.zip`（SHA256 校验 + `backup/` 自动回滚），12h 后台静默下载并在托盘与 HUD 提示一键重启生效；底层壳变更时自动触发 `shellVersion` 升级；
  - 保留与「什亭之匣」的配置文件实时双向联动。
- **三端统一聚合与分页筛选（Antigravity / Codex / DeepSeek Harness）**：
  - 底部紧凑条自动跟随当前活跃 Harness（DeepSeek Harness 无官方百分比时展示今日 Token 或自定义日预算进度条）；
  - 4 页什亭 HUD 气泡内置 `总览 | AGY | Codex | DSH` 快速筛选与在线绿点提示。
- **前台焦点日夜样式自动仲裁 + 多 Harness 彩蛋**：
  - 自动读取 Antigravity（`config.json` / `shittim-config.json`）、Codex（`config.toml` `appearanceTheme`）与 DeepSeek Harness（皮肤/系统主题）的明暗配置；
  - 多端昼夜冲突时默认按**当前前台焦点窗口**（400ms 防抖）平滑切换阿罗娜 / 普拉娜，也支持锁定跟随单一软件或系统主题；
  - 同时开启 2 个或 3 个 Harness（或出现昼夜冲突）时触发专属人设彩蛋台词与表情状态（30 分钟同组合冷却防刷屏）。
- **双模式表情差分扩展（Spine 动态 + 2D 自定义差分包）**：
  - 内聚阿罗娜/普拉娜完整 Spine 3.8 骨骼与日中双语 `.ogg` 语音；
  - 新增外部 `expressions/<arona|plana>/` 差分目录，只需放入透明 PNG/WebP（如 `idle.png`、`thinking.png`、`multi_harness.png` 等）即可零代码热加载生效。
- **随三端自启动（极轻守望 · 三重防重开）**：
  - 控制面板一键开启「随 Antigravity / Codex / DeepSeek Harness 自动启动」，由约 3MB 内存的极轻 Rust 守望进程按勾选列表拉起挂件，配合 Named Mutex + PID 锁 + Electron 单实例锁绝不重复启动；三端全关时默认自动退出释放内存。

## 开发与构建

```powershell
# 1. 安装依赖（首次）
npm install

# 2. 编译极轻 Rust 守望与热更新引擎（约 1MB，绝不修改 Antigravity 文件）
npm run build:engine

# 3. 本地开发模式直接启动独立 Electron 挂件（或双击 scripts\install.bat）
npm run start:dev

# 4. 运行全量测试（JS 单测 + Rust 单测）
npm test

# 5. 构建 Windows 独立安装包（NSIS + 便携版）与热更新 runtime.zip
npm run build:release
```

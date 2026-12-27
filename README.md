# SkillManager

> Windows 下一款用 Rust + egui 编写的本地 AI Agent **Skills & Rules** 统一管理工具，纯本地离线运行。  
> A fast, offline-first local AI Agent **Skills & Rules** manager for Windows, built with Rust & egui.

[简体中文](#简体中文) | [English](#english)

---

<a id="简体中文"></a>
## 简体中文

### 功能亮点

- **Skills 与 Rules 统一管理**：顶部一键切换 `Skills` / `Rules` 视图，支持单文件规则（如 `CLAUDE.md`、`GEMINI.md`、`AGENTS.md`、`.cursorrules`、`QWEN.md`）以及目录型规则（如 `.cursor/rules`、`.claude/rules`、`.agents/rules`、`.kiro/steering`），并对多 Agent 共享规则自动去重。
- **内置 25 种常见 Agent 约定路径**：开箱自动扫描用户级与项目级目录，支持搜索过滤与一键覆盖默认路径。
- **自定义 Agent（同时指定 Skills 与 Rules 位置）**：在「设置 → 自定义 Agent」中可添加并编辑自定义 Agent，分别指定用户级/项目级的 Skills 目录和 Rules 文件或目录（多个路径可用 `;` 分隔）。
- **右键菜单与固定操作栏**：列表卡片支持右键快捷菜单（及 `⋯` 菜单按钮），右侧详情面板顶部操作栏固定不随正文滚走，随时一键执行：启用/停用（`.disabled` 后缀）、打开文件夹、外部编辑、复制路径、复制到其他目录、备份、导出 ZIP、重命名、移入回收站。
- **Markdown 排版预览与源码编辑**：内置轻量 Markdown 排版预览（支持标题、列表、引用、代码块与 Frontmatter 元数据展示），也可切换到「源码编辑」直接修改并按 `Ctrl+S` 保存。
- **人体工学与可读性优化**：内置 Noto Sans CJK SC 字体，支持顶部 `A-` / `A+` 界面缩放（80%–180%）与深色/浅色主题切换，支持快捷键 `F5` / `Ctrl+R`（刷新）、`Ctrl+F`（聚焦搜索）、`Ctrl+S`（保存）、`Esc`（关闭弹窗）。
- **标准 ZIP 备份**：支持单个备份、当前筛选列表批量备份与独立导出，默认保存在 EXE 同级 `skill-backup\` 目录，含完整 `manifest.json` 清单。

### 快速使用

1. 前往 [Releases](https://github.com/account-2678/skill-manager/releases) 下载最新的 `SkillManager.exe`，放入任意可写目录（例如 `D:\SkillManager\`）。
2. 双击运行 `SkillManager.exe`（Windows 10/11 64 位，无需安装 Python / Node.js / Rust）。
3. 点击右上角 **「设置」** 可添加项目根目录、自定义目录或自定义 Agent（同时配置其 Skills 与 Rules 路径）。

> 请将程序放置在可写目录，避免放在 `C:\Program Files` 等受保护目录导致 `skill-backup` 创建失败。

### 内置 Agent 支持列表

| Agent | 用户级 Skills | 项目级 Skills | 用户级 Rules | 项目级 Rules |
|---|---|---|---|---|
| Antigravity | `~/.gemini/config/skills` | `.agents/skills`; `.agent/skills` | `~/.gemini/GEMINI.md`; `~/.gemini/config/rules` | `.agents/rules`; `.agent/rules`; `GEMINI.md`; `AGENTS.md` |
| Claude Code | `~/.claude/skills` | `.claude/skills` | `~/.claude/CLAUDE.md`; `~/.claude/rules` | `CLAUDE.md`; `CLAUDE.local.md`; `.claude/rules` |
| OpenAI Codex | `~/.codex/skills` | `.codex/skills` | `~/.codex/AGENTS.md` | `AGENTS.md` |
| Cursor | `~/.cursor/skills` | `.cursor/skills` | — | `.cursor/rules`; `.cursorrules` |
| Gemini CLI | `~/.gemini/skills` | `.gemini/skills` | `~/.gemini/GEMINI.md` | `GEMINI.md` |
| WorkBuddy | `~/.workbuddy/skills` | `.workbuddy/skills` | `~/.workbuddy/rules` | `.workbuddy/rules` |
| WorkBuddy AI（国际版） | `~/.workbuddy-ai/skills` | `.workbuddy-ai/skills` | `~/.workbuddy-ai/rules` | `.workbuddy-ai/rules` |
| MiniMax Code | `~/.minimax/skills` | `.minimax/skills` | — | — |
| Pi Agent | `~/.pi/agent/skills` | `.pi/skills` | `~/.pi/agent/AGENTS.md` | `AGENTS.md` |
| ZCode | `~/.zcode/skills` | `.zcode/skills` | — | — |
| StepCode | `~/.stepcode/agent/skills` | `.stepcode/skills` | — | — |
| OpenCode | `~/.config/opencode/skills` | `.opencode/skills` | `~/.config/opencode/AGENTS.md` | `AGENTS.md` |
| Agent Skills 通用目录 | `~/.agents/skills` | `.agents/skills` | — | `AGENTS.md` |
| GitHub Copilot CLI | `~/.copilot/skills` | `.copilot/skills` | `~/.copilot/copilot-instructions.md` | `.github/copilot-instructions.md`; `.github/instructions` |
| OpenClaw | `~/.openclaw/skills` | `.openclaw/skills` | — | — |
| Windsurf | `~/.codeium/windsurf/skills` | — | `~/.codeium/windsurf/memories/global_rules.md` | `.windsurf/rules`; `.windsurfrules` |
| Amp | `~/.config/amp/skills` | — | `~/.config/amp/AGENTS.md` | `AGENTS.md` |
| Goose | `~/.config/goose/skills` | `.goose/skills` | `~/.config/goose/.goosehints` | `.goosehints` |
| Qwen Code | `~/.qwen/skills` | `.qwen/skills` | `~/.qwen/QWEN.md` | `QWEN.md` |
| Trae | `~/.trae/skills` | `.trae/skills` | — | `.trae/rules` |
| Kiro | `~/.kiro/skills` | `.kiro/skills` | `~/.kiro/steering` | `.kiro/steering` |
| Qoder | `~/.qoder/skills` | `.qoder/skills` | — | `.qoder/rules` |
| Kilo Code | `~/.kilocode/skills` | `.kilocode/skills` | `~/.kilocode/rules` | `.kilocode/rules` |
| Roo Code | `~/.roo/skills` | `.roo/skills` | `~/.roo/rules` | `.roo/rules`; `.roorules` |
| Continue | `~/.continue/skills` | `.continue/skills` | `~/.continue/rules` | `.continue/rules` |

支持的环境变量覆盖：`WORKBUDDY_CONFIG_DIR`、`WORKBUDDY_AI_CONFIG_DIR`、`MINIMAX_DATA_DIR`（找不到时回退至 `MAVIS_DATA_DIR`）。

### 配置与备份位置

- **配置文件**：`%APPDATA%\SkillManagerRust\config.json`（可通过 `SKILLMANAGER_CONFIG_DIR` 覆盖）
- **备份目录**：`SkillManager.exe` 同级目录下的 `skill-backup\`

### 从源码构建

需要 Rust 1.85+ 及 Windows MSVC 或 MinGW-w64 工具链：

```powershell
cargo test
cargo build --release
copy target\release\skillmanager.exe SkillManager.exe
```

---

<a id="english"></a>
## English

### Highlights

- **Unified Skills & Rules Hub**: Switch cleanly between `Skills` and `Rules` views. Supports both single-file rules (`CLAUDE.md`, `GEMINI.md`, `AGENTS.md`, `.cursorrules`, `QWEN.md`, etc.) and directory-based rules (`.cursor/rules`, `.claude/rules`, `.agents/rules`, `.kiro/steering`, etc.), with automatic deduplication for shared rule files.
- **25 Built-in Agent Profiles**: Automatically discovers user-level and project-level paths out of the box, with per-agent Skills & Rules path overrides.
- **Custom Agents (Skills + Rules)**: Define custom agents under **Settings → Custom Agents** with dedicated user-level and project-level paths for both Skills and Rules (multiple paths separated by `;`).
- **Context Menu & Sticky Action Bar**: Right-click any card (or click `⋯`) for instant actions—Enable/Disable (`.disabled` suffix), Open Folder, Open Externally, Copy Path, Copy To…, Backup, Export ZIP, Rename, or Move to Recycle Bin. The detail pane keeps its action bar pinned at the top while scrolling content below.
- **Markdown Preview & Inline Editor**: Read `SKILL.md` and Rules with clean typography, Frontmatter metadata cards, and code blocks—or switch to **Source Edit** and save directly (`Ctrl+S`).
- **Ergonomics & Accessibility**: Embedded Noto Sans CJK SC font, live UI zoom (`A-` / `A+`, 80%–180%), Dark/Light theme toggle, and keyboard shortcuts (`F5` / `Ctrl+R` refresh, `Ctrl+F` search, `Ctrl+S` save, `Esc` close modals).
- **Portable ZIP Backups**: Back up individual items or the entire filtered list into `skill-backup\` alongside `SkillManager.exe`, complete with `manifest.json`.

### Quick Start

1. Download `SkillManager.exe` from [Releases](https://github.com/account-2678/skill-manager/releases) and place it in a writable folder (e.g. `D:\SkillManager\`).
2. Double-click `SkillManager.exe` on Windows 10/11 (64-bit). No Python, Node.js, or Rust runtime required.
3. Open **Settings** in the top bar to add project roots, custom directories, or custom agents.

### Configuration & Backup Paths

- **Config file**: `%APPDATA%\SkillManagerRust\config.json` (override via `SKILLMANAGER_CONFIG_DIR`)
- **Backup folder**: `skill-backup\` next to `SkillManager.exe`
- **Env overrides**: `WORKBUDDY_CONFIG_DIR`, `WORKBUDDY_AI_CONFIG_DIR`, `MINIMAX_DATA_DIR` (falls back to `MAVIS_DATA_DIR`)

### Build from Source

Requires Rust 1.85+ with Windows MSVC or MinGW-w64 toolchain:

```powershell
cargo test
cargo build --release
copy target\release\skillmanager.exe SkillManager.exe
```

## License

- Source code: [GPL-3.0](LICENSE)
- Embedded font `NotoSansCJKsc-Regular.otf`: SIL Open Font License 1.1 (`assets/NotoSansCJK-LICENSE.txt`)

/// 内置 Agent 的约定路径。
///
/// * `global_path` / `project_path`：Skills 目录（多个路径用 `;` 分隔）
/// * `global_rules` / `project_rules`：Rules 位置，可以是单个文件（如 `CLAUDE.md`）
///   也可以是目录（如 `.cursor/rules`），多个路径用 `;` 分隔
///
/// 这些只是常见约定，用户可以在「目录设置」中覆盖。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub global_path: &'static str,
    pub project_path: &'static str,
    pub global_rules: &'static str,
    pub project_rules: &'static str,
    pub note: &'static str,
}

macro_rules! agent {
    ($id:literal, $name:literal, $global:literal, $project:literal, $grules:literal, $prules:literal, $note:literal) => {
        AgentProfile {
            id: $id,
            name: $name,
            global_path: $global,
            project_path: $project,
            global_rules: $grules,
            project_rules: $prules,
            note: $note,
        }
    };
}

pub const BUILTIN_AGENTS: &[AgentProfile] = &[
    agent!("antigravity", "Antigravity", "~/.gemini/config/skills", ".agents/skills;.agent/skills",
        "~/.gemini/GEMINI.md;~/.gemini/config/rules", ".agents/rules;.agent/rules;GEMINI.md;AGENTS.md", "Google Antigravity"),
    agent!("claude", "Claude Code", "~/.claude/skills", ".claude/skills",
        "~/.claude/CLAUDE.md;~/.claude/rules", "CLAUDE.md;CLAUDE.local.md;.claude/rules", "Anthropic Claude Code"),
    agent!("codex", "OpenAI Codex", "~/.codex/skills", ".codex/skills",
        "~/.codex/AGENTS.md", "AGENTS.md", "OpenAI Codex CLI"),
    agent!("cursor", "Cursor", "~/.cursor/skills", ".cursor/skills",
        "", ".cursor/rules;.cursorrules", "Cursor；支持嵌套 skills，用户级 Rules 存在设置中"),
    agent!("gemini", "Gemini CLI", "~/.gemini/skills", ".gemini/skills",
        "~/.gemini/GEMINI.md", "GEMINI.md", "Google Gemini CLI"),
    agent!("workbuddy", "WorkBuddy", "~/.workbuddy/skills", ".workbuddy/skills",
        "~/.workbuddy/rules", ".workbuddy/rules", "腾讯 WorkBuddy；支持 WORKBUDDY_CONFIG_DIR"),
    agent!("workbuddy_ai", "WorkBuddy AI（国际版）", "~/.workbuddy-ai/skills", ".workbuddy-ai/skills",
        "~/.workbuddy-ai/rules", ".workbuddy-ai/rules", "WorkBuddy 国际版；支持 WORKBUDDY_AI_CONFIG_DIR"),
    agent!("minimax", "MiniMax Code", "~/.minimax/skills", ".minimax/skills",
        "", "", "MiniMax Code；支持 MINIMAX_DATA_DIR，旧版数据目录为 ~/.mavis"),
    agent!("pi", "Pi Agent", "~/.pi/agent/skills", ".pi/skills",
        "~/.pi/agent/AGENTS.md", "AGENTS.md", "Pi coding agent"),
    agent!("zcode", "ZCode", "~/.zcode/skills", ".zcode/skills",
        "", "", "ZCode CLI；部分版本也读取 .agents/skills"),
    agent!("stepcode", "StepCode", "~/.stepcode/agent/skills", ".stepcode/skills",
        "", "", "阶跃星辰 StepCode"),
    agent!("opencode", "OpenCode", "~/.config/opencode/skills", ".opencode/skills",
        "~/.config/opencode/AGENTS.md", "AGENTS.md", "OpenCode"),
    agent!("agents", "Agent Skills 通用目录", "~/.agents/skills", ".agents/skills",
        "", "AGENTS.md", "跨工具 Agent Skills / AGENTS.md 标准"),
    agent!("copilot", "GitHub Copilot CLI", "~/.copilot/skills", ".copilot/skills",
        "~/.copilot/copilot-instructions.md", ".github/copilot-instructions.md;.github/instructions", "GitHub Copilot CLI"),
    agent!("openclaw", "OpenClaw", "~/.openclaw/skills", ".openclaw/skills",
        "", "", "OpenClaw"),
    agent!("windsurf", "Windsurf", "~/.codeium/windsurf/skills", "",
        "~/.codeium/windsurf/memories/global_rules.md", ".windsurf/rules;.windsurfrules", "Windsurf 用户目录"),
    agent!("amp", "Amp", "~/.config/amp/skills", "",
        "~/.config/amp/AGENTS.md", "AGENTS.md", "Sourcegraph Amp"),
    agent!("goose", "Goose", "~/.config/goose/skills", ".goose/skills",
        "~/.config/goose/.goosehints", ".goosehints", "Block Goose"),
    agent!("qwen", "Qwen Code", "~/.qwen/skills", ".qwen/skills",
        "~/.qwen/QWEN.md", "QWEN.md", "Qwen Code"),
    agent!("trae", "Trae", "~/.trae/skills", ".trae/skills",
        "", ".trae/rules", "Trae IDE"),
    agent!("kiro", "Kiro", "~/.kiro/skills", ".kiro/skills",
        "~/.kiro/steering", ".kiro/steering", "Kiro（Rules 称为 Steering）"),
    agent!("qoder", "Qoder", "~/.qoder/skills", ".qoder/skills",
        "", ".qoder/rules", "Qoder"),
    agent!("kilocode", "Kilo Code", "~/.kilocode/skills", ".kilocode/skills",
        "~/.kilocode/rules", ".kilocode/rules", "Kilo Code"),
    agent!("roo", "Roo Code", "~/.roo/skills", ".roo/skills",
        "~/.roo/rules", ".roo/rules;.roorules", "Roo Code"),
    agent!("continue", "Continue", "~/.continue/skills", ".continue/skills",
        "~/.continue/rules", ".continue/rules", "Continue"),
];

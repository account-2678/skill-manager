use anyhow::Result;
use chrono::{DateTime, Local};
use egui::{
    Align, Color32, FontFamily, FontId, Key, Layout, RichText, ScrollArea, Sense, Stroke,
    TextStyle, Ui, Visuals,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use crate::agents::BUILTIN_AGENTS;
use crate::backup::{
    backup_rule, backup_rules, backup_skill, backup_skills, ensure_backup_dir, export_rule,
    export_skill,
};
use crate::core::{
    all_sources, builtin_default_skills, copy_skill, delete_skill, destination_options, expand_path,
    find_skill_file, format_size, import_skill_folder, open_path, rename_skill,
    rule_destination_options, save_text_file, scan_sources, set_skill_disabled, skill_files,
    split_paths, validate_folder_name, Config, CustomAgentEntry, FileEntry, ScanResult, Skill,
    Source, SourceKind,
};
use crate::rules::{
    copy_rule, create_rule_file, delete_rule, import_rule_file, rename_rule, set_rule_disabled,
    Rule,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Skills,
    Rules,
}

impl Mode {
    fn key(self) -> &'static str {
        match self {
            Mode::Skills => "skills",
            Mode::Rules => "rules",
        }
    }

    fn from_key(value: &str) -> Self {
        match value {
            "rules" => Mode::Rules,
            _ => Mode::Skills,
        }
    }

    fn item_noun(self) -> &'static str {
        match self {
            Mode::Skills => "Skill",
            Mode::Rules => "Rule",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    Enabled,
    Disabled,
    Duplicate,
    Error,
}

impl Filter {
    fn label(self, mode: Mode) -> &'static str {
        match (self, mode) {
            (Filter::All, _) => "全部状态",
            (Filter::Enabled, _) => "已启用",
            (Filter::Disabled, _) => "已停用",
            (Filter::Duplicate, Mode::Skills) => "同名 Skill",
            (Filter::Duplicate, Mode::Rules) => "同名 Rule",
            (Filter::Error, _) => "读取异常",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Enabled => "enabled",
            Filter::Disabled => "disabled",
            Filter::Duplicate => "duplicate",
            Filter::Error => "error",
        }
    }

    fn from_key(value: &str) -> Self {
        match value {
            "enabled" => Filter::Enabled,
            "disabled" => Filter::Disabled,
            "duplicate" => Filter::Duplicate,
            "error" => Filter::Error,
            _ => Filter::All,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Name,
    Agent,
    Modified,
    Size,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Name => "按名称",
            Sort::Agent => "按 Agent",
            Sort::Modified => "按修改时间",
            Sort::Size => "按大小",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Agent => "agent",
            Sort::Modified => "modified",
            Sort::Size => "size",
        }
    }

    fn from_key(value: &str) -> Self {
        match value {
            "agent" => Sort::Agent,
            "modified" => Sort::Modified,
            "size" => Sort::Size,
            _ => Sort::Name,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    CustomAgents,
    BuiltinAgents,
    ProjectsAndDirs,
    Appearance,
}

#[derive(Clone, Copy)]
struct Palette {
    panel_bg: Color32,
    card_bg: Color32,
    card_hover: Color32,
    card_selected: Color32,
    card_border: Color32,
    accent: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    code_bg: Color32,
    ok: Color32,
    warn: Color32,
    danger: Color32,
    info: Color32,
}

impl Palette {
    fn from_dark(dark: bool) -> Self {
        if dark {
            Self {
                panel_bg: Color32::from_rgb(13, 19, 31),
                card_bg: Color32::from_rgb(20, 29, 47),
                card_hover: Color32::from_rgb(28, 41, 66),
                card_selected: Color32::from_rgb(18, 56, 68),
                card_border: Color32::from_rgb(44, 61, 88),
                accent: Color32::from_rgb(45, 212, 191),
                text_primary: Color32::from_rgb(232, 238, 248),
                text_secondary: Color32::from_rgb(156, 172, 196),
                code_bg: Color32::from_rgb(9, 14, 24),
                ok: Color32::from_rgb(52, 211, 153),
                warn: Color32::from_rgb(251, 191, 36),
                danger: Color32::from_rgb(248, 113, 113),
                info: Color32::from_rgb(96, 165, 250),
            }
        } else {
            Self {
                panel_bg: Color32::from_rgb(244, 246, 250),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_hover: Color32::from_rgb(236, 242, 250),
                card_selected: Color32::from_rgb(220, 245, 242),
                card_border: Color32::from_rgb(205, 214, 228),
                accent: Color32::from_rgb(13, 148, 136),
                text_primary: Color32::from_rgb(20, 30, 48),
                text_secondary: Color32::from_rgb(82, 96, 118),
                code_bg: Color32::from_rgb(238, 242, 248),
                ok: Color32::from_rgb(5, 150, 105),
                warn: Color32::from_rgb(217, 119, 6),
                danger: Color32::from_rgb(220, 38, 38),
                info: Color32::from_rgb(37, 99, 235),
            }
        }
    }
}

enum JobResult {
    Scan(ScanResult),
    Message(String, bool),
}

struct Job {
    label: String,
    receiver: Receiver<Result<JobResult>>,
}

#[derive(Clone)]
enum TargetItem {
    Skill(Skill),
    Rule(Rule),
}

impl TargetItem {
    fn name(&self) -> &str {
        match self {
            TargetItem::Skill(skill) => &skill.name,
            TargetItem::Rule(rule) => &rule.name,
        }
    }

    fn folder_or_file_name(&self) -> &str {
        match self {
            TargetItem::Skill(skill) => &skill.folder_name,
            TargetItem::Rule(rule) => &rule.file_name,
        }
    }

    fn disabled(&self) -> bool {
        match self {
            TargetItem::Skill(skill) => skill.disabled,
            TargetItem::Rule(rule) => rule.disabled,
        }
    }

    fn path(&self) -> &PathBuf {
        match self {
            TargetItem::Skill(skill) => &skill.path,
            TargetItem::Rule(rule) => &rule.path,
        }
    }

    fn noun(&self) -> &'static str {
        match self {
            TargetItem::Skill(_) => "Skill",
            TargetItem::Rule(_) => "Rule",
        }
    }
}

enum Action {
    SetMode(Mode),
    SelectSource(String),
    SelectSkill(String),
    SelectRule(String),
    Refresh,
    Settings(SettingsTab),
    OpenBackupDir,
    BackupAll,
    Import,
    NewRule,
    SaveEditor,
    BackupItem(TargetItem),
    CopyItem(TargetItem),
    ExportItem(TargetItem),
    OpenFolder(TargetItem),
    OpenExternalFile(TargetItem),
    CopyPath(PathBuf),
    ToggleItem(TargetItem),
    RenameItem(TargetItem),
    DeleteItem(TargetItem),
}

enum SettingsAction {
    SaveAll,
    ResetSkills(String),
    ResetRules(String),
    BrowseBuiltinSkills(String),
    BrowseBuiltinRulesDir(String),
    BrowseBuiltinRulesFile(String),
    AddProject,
    RemoveProject(String),
    BrowseCustomDir,
    AddCustomDir,
    RemoveCustomDir(String),
    BrowseNewAgentSkills,
    BrowseNewAgentRulesDir,
    BrowseNewAgentRulesFile,
    AddCustomAgent,
    BrowseAgentSkills(String),
    BrowseAgentRulesDir(String),
    BrowseAgentRulesFile(String),
    RemoveCustomAgent(String),
}

struct SettingsDraft {
    builtin_skills: HashMap<String, String>,
    builtin_rules: HashMap<String, String>,
    custom_agents: Vec<CustomAgentEntry>,
    new_agent: CustomAgentEntry,
    new_custom_name: String,
    new_custom_path: String,
    builtin_filter: String,
}

impl SettingsDraft {
    fn from_config(config: &Config) -> Self {
        let mut builtin_skills = HashMap::new();
        let mut builtin_rules = HashMap::new();
        for agent in BUILTIN_AGENTS {
            let skills = config
                .path_overrides
                .get(agent.id)
                .cloned()
                .unwrap_or_else(|| builtin_default_skills(agent));
            let rules = config
                .rules_overrides
                .get(agent.id)
                .cloned()
                .unwrap_or_else(|| agent.global_rules.to_string());
            builtin_skills.insert(agent.id.to_string(), skills);
            builtin_rules.insert(agent.id.to_string(), rules);
        }
        Self {
            builtin_skills,
            builtin_rules,
            custom_agents: config.custom_agents.clone(),
            new_agent: CustomAgentEntry::default(),
            new_custom_name: String::new(),
            new_custom_path: String::new(),
            builtin_filter: String::new(),
        }
    }
}

pub struct SkillManagerApp {
    ctx: egui::Context,
    config: Config,
    sources: Vec<Source>,
    skills: Vec<Skill>,
    rules: Vec<Rule>,
    mode: Mode,
    selected_skill: Option<Skill>,
    selected_rule: Option<Rule>,
    selected_files: Vec<FileEntry>,
    editor_text: String,
    editor_dirty: bool,
    preview_edit_mode: bool,
    source_filter: String,
    search: String,
    focus_search: bool,
    filter: Filter,
    sort: Sort,
    skill_counts: HashMap<String, usize>,
    rule_counts: HashMap<String, usize>,
    duplicate_skill_names: HashSet<String>,
    duplicate_rule_names: HashSet<String>,
    status: String,
    last_error: Option<String>,
    job: Option<Job>,
    pending_scan: bool,
    settings_open: bool,
    settings_tab: SettingsTab,
    settings_draft: SettingsDraft,
    import_open: bool,
    import_mode: Mode,
    import_path: String,
    import_dest: usize,
    import_move: bool,
    new_rule_open: bool,
    new_rule_name: String,
    new_rule_dest: usize,
    new_rule_content: String,
    modal_target: Option<TargetItem>,
    copy_open: bool,
    copy_dest: usize,
    rename_open: bool,
    rename_value: String,
    delete_open: bool,
}

impl SkillManagerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "noto_cjk".into(),
            std::sync::Arc::new(egui::FontData::from_owned(
                include_bytes!("../assets/NotoSansCJKsc-Regular.otf").to_vec(),
            )),
        );
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .push("noto_cjk".into());
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .push("noto_cjk".into());
        cc.egui_ctx.set_fonts(fonts);

        let config = Config::load();
        configure_style(&cc.egui_ctx, &config);

        let sources = all_sources(&config);
        let source_filter = if config.last_source == "all" {
            "all".into()
        } else if sources.iter().any(|source| source.id == config.last_source) {
            config.last_source.clone()
        } else {
            "all".into()
        };
        let mode = Mode::from_key(&config.last_mode);
        let filter = Filter::from_key(&config.last_filter);
        let sort = Sort::from_key(&config.last_sort);
        let settings_draft = SettingsDraft::from_config(&config);

        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            config,
            sources,
            skills: Vec::new(),
            rules: Vec::new(),
            mode,
            selected_skill: None,
            selected_rule: None,
            selected_files: Vec::new(),
            editor_text: String::new(),
            editor_dirty: false,
            preview_edit_mode: false,
            source_filter,
            search: String::new(),
            focus_search: false,
            filter,
            sort,
            skill_counts: HashMap::new(),
            rule_counts: HashMap::new(),
            duplicate_skill_names: HashSet::new(),
            duplicate_rule_names: HashSet::new(),
            status: "准备扫描本地 Skills 与 Rules…".into(),
            last_error: None,
            job: None,
            pending_scan: false,
            settings_open: false,
            settings_tab: SettingsTab::CustomAgents,
            settings_draft,
            import_open: false,
            import_mode: Mode::Skills,
            import_path: String::new(),
            import_dest: 0,
            import_move: false,
            new_rule_open: false,
            new_rule_name: String::new(),
            new_rule_dest: 0,
            new_rule_content: String::new(),
            modal_target: None,
            copy_open: false,
            copy_dest: 0,
            rename_open: false,
            rename_value: String::new(),
            delete_open: false,
        };
        app.start_scan();
        app
    }

    fn palette(&self) -> Palette {
        Palette::from_dark(self.config.dark_mode)
    }

    fn start_scan(&mut self) {
        if self.job.is_some() {
            self.pending_scan = true;
            return;
        }
        self.status = "正在扫描本地 Skills 与 Rules…".into();
        self.last_error = None;
        let sources = self.sources.clone();
        self.spawn_job("扫描", move || Ok(JobResult::Scan(scan_sources(&sources))));
    }

    fn spawn_job<F>(&mut self, label: impl Into<String>, task: F)
    where
        F: FnOnce() -> Result<JobResult> + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = task();
            let _ = sender.send(result);
            ctx.request_repaint();
        });
        self.job = Some(Job {
            label: label.into(),
            receiver,
        });
    }

    fn apply_scan(&mut self, result: ScanResult) {
        let old_skill_id = self.selected_skill.as_ref().map(|skill| skill.id.clone());
        let old_rule_id = self.selected_rule.as_ref().map(|rule| rule.id.clone());

        self.skills = result.skills();
        self.rules = result.rules();

        self.skill_counts.clear();
        self.rule_counts.clear();
        let mut skill_names: HashMap<String, usize> = HashMap::new();
        let mut rule_names: HashMap<String, usize> = HashMap::new();
        let mut total_size = 0u64;

        for skill in &self.skills {
            *self.skill_counts.entry(skill.source_id.clone()).or_default() += 1;
            *skill_names.entry(skill.name_key()).or_default() += 1;
            total_size += skill.size_bytes;
        }
        for rule in &self.rules {
            *self.rule_counts.entry(rule.source_id.clone()).or_default() += 1;
            *rule_names.entry(rule.name_key()).or_default() += 1;
            total_size += rule.size_bytes;
        }

        self.duplicate_skill_names = skill_names
            .into_iter()
            .filter(|(_, count)| *count > 1)
            .map(|(name, _)| name)
            .collect();
        self.duplicate_rule_names = rule_names
            .into_iter()
            .filter(|(_, count)| *count > 1)
            .map(|(name, _)| name)
            .collect();

        self.selected_skill = old_skill_id
            .as_ref()
            .and_then(|id| self.skills.iter().find(|skill| &skill.id == id).cloned())
            .or_else(|| self.skills.first().cloned());
        self.selected_rule = old_rule_id
            .as_ref()
            .and_then(|id| self.rules.iter().find(|rule| &rule.id == id).cloned())
            .or_else(|| self.rules.first().cloned());
        self.refresh_selected_content();

        let errors = result.errors();
        self.status = format!(
            "扫描完成 · {} 个 Skill · {} 个 Rule · {}{}",
            self.skills.len(),
            self.rules.len(),
            format_size(total_size),
            if errors.is_empty() {
                String::new()
            } else {
                format!(" · {} 个来源有异常", errors.len())
            }
        );
        if let Some(error) = errors.first() {
            self.last_error = Some(error.clone());
        }
    }

    fn refresh_selected_content(&mut self) {
        self.editor_dirty = false;
        match self.mode {
            Mode::Skills => {
                if let Some(skill) = &self.selected_skill {
                    self.editor_text = skill.raw_text.clone();
                    self.selected_files = skill_files(skill);
                } else {
                    self.editor_text.clear();
                    self.selected_files.clear();
                }
            }
            Mode::Rules => {
                self.selected_files.clear();
                if let Some(rule) = &self.selected_rule {
                    self.editor_text = rule.raw_text.clone();
                } else {
                    self.editor_text.clear();
                }
            }
        }
    }

    fn select_skill(&mut self, id: &str) {
        if self.selected_skill.as_ref().map(|s| s.id.as_str()) == Some(id) {
            return;
        }
        if let Some(skill) = self.skills.iter().find(|skill| skill.id == id).cloned() {
            self.selected_skill = Some(skill);
            if self.mode == Mode::Skills {
                self.refresh_selected_content();
            }
        }
    }

    fn select_rule(&mut self, id: &str) {
        if self.selected_rule.as_ref().map(|r| r.id.as_str()) == Some(id) {
            return;
        }
        if let Some(rule) = self.rules.iter().find(|rule| rule.id == id).cloned() {
            self.selected_rule = Some(rule);
            if self.mode == Mode::Rules {
                self.refresh_selected_content();
            }
        }
    }

    fn visible_skills(&self) -> Vec<Skill> {
        let query = self.search.trim().to_lowercase();
        let mut items: Vec<Skill> = self
            .skills
            .iter()
            .filter(|skill| self.source_filter == "all" || skill.source_id == self.source_filter)
            .filter(|skill| {
                if query.is_empty() {
                    true
                } else {
                    skill.name.to_lowercase().contains(&query)
                        || skill.folder_name.to_lowercase().contains(&query)
                        || skill.description.to_lowercase().contains(&query)
                        || skill.agent_name.to_lowercase().contains(&query)
                        || skill.source_name.to_lowercase().contains(&query)
                }
            })
            .filter(|skill| match self.filter {
                Filter::All => true,
                Filter::Enabled => !skill.disabled && skill.error.is_empty(),
                Filter::Disabled => skill.disabled,
                Filter::Duplicate => self.duplicate_skill_names.contains(&skill.name_key()),
                Filter::Error => !skill.error.is_empty(),
            })
            .cloned()
            .collect();

        match self.sort {
            Sort::Name => items.sort_by(|a, b| a.name_key().cmp(&b.name_key())),
            Sort::Agent => items.sort_by(|a, b| {
                a.agent_name
                    .to_lowercase()
                    .cmp(&b.agent_name.to_lowercase())
                    .then_with(|| a.name_key().cmp(&b.name_key()))
            }),
            Sort::Modified => items.sort_by(|a, b| b.modified_at.cmp(&a.modified_at)),
            Sort::Size => items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes)),
        }
        items
    }

    fn visible_rules(&self) -> Vec<Rule> {
        let query = self.search.trim().to_lowercase();
        let mut items: Vec<Rule> = self
            .rules
            .iter()
            .filter(|rule| self.source_filter == "all" || rule.source_id == self.source_filter)
            .filter(|rule| {
                if query.is_empty() {
                    true
                } else {
                    rule.name.to_lowercase().contains(&query)
                        || rule.file_name.to_lowercase().contains(&query)
                        || rule.description.to_lowercase().contains(&query)
                        || rule.agent_name.to_lowercase().contains(&query)
                        || rule.source_name.to_lowercase().contains(&query)
                        || rule.raw_text.to_lowercase().contains(&query)
                }
            })
            .filter(|rule| match self.filter {
                Filter::All => true,
                Filter::Enabled => !rule.disabled && rule.error.is_empty(),
                Filter::Disabled => rule.disabled,
                Filter::Duplicate => self.duplicate_rule_names.contains(&rule.name_key()),
                Filter::Error => !rule.error.is_empty(),
            })
            .cloned()
            .collect();

        match self.sort {
            Sort::Name => items.sort_by(|a, b| a.name_key().cmp(&b.name_key())),
            Sort::Agent => items.sort_by(|a, b| {
                a.agent_name
                    .to_lowercase()
                    .cmp(&b.agent_name.to_lowercase())
                    .then_with(|| a.name_key().cmp(&b.name_key()))
            }),
            Sort::Modified => items.sort_by(|a, b| b.modified_at.cmp(&a.modified_at)),
            Sort::Size => items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes)),
        }
        items
    }

    fn save_ui_state(&mut self) {
        self.config.last_source = self.source_filter.clone();
        self.config.last_filter = self.filter.key().into();
        self.config.last_sort = self.sort.key().into();
        self.config.last_mode = self.mode.key().into();
        let _ = self.config.save();
    }

    fn set_zoom(&mut self, scale: f32) {
        let clamped = (scale * 20.0).round() / 20.0;
        self.config.ui_scale = clamped.clamp(0.8, 1.8);
        self.ctx.set_zoom_factor(self.config.ui_scale);
        let _ = self.config.save();
    }

    fn toggle_theme(&mut self) {
        self.config.dark_mode = !self.config.dark_mode;
        configure_style(&self.ctx, &self.config);
        let _ = self.config.save();
    }

    fn open_settings(&mut self, tab: SettingsTab) {
        self.settings_draft = SettingsDraft::from_config(&self.config);
        self.settings_tab = tab;
        self.settings_open = true;
    }

    fn active_target(&self) -> Option<TargetItem> {
        match self.mode {
            Mode::Skills => self.selected_skill.clone().map(TargetItem::Skill),
            Mode::Rules => self.selected_rule.clone().map(TargetItem::Rule),
        }
    }

    fn save_current_editor(&mut self) {
        let target_path = match self.mode {
            Mode::Skills => self.selected_skill.as_ref().and_then(|s| s.skill_file()),
            Mode::Rules => self.selected_rule.as_ref().map(|r| r.path.clone()),
        };
        let Some(path) = target_path else {
            self.last_error = Some("当前选中项没有可保存的文件".into());
            return;
        };
        match save_text_file(&path, &self.editor_text) {
            Ok(()) => {
                self.editor_dirty = false;
                self.last_error = None;
                self.status = format!("已保存: {}", path.display());
                self.pending_scan = true;
            }
            Err(exc) => {
                self.last_error = Some(exc.to_string());
            }
        }
    }

    fn apply_settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::SaveAll => {
                for agent in BUILTIN_AGENTS {
                    let default_skills = builtin_default_skills(agent);
                    if let Some(value) = self.settings_draft.builtin_skills.get(agent.id) {
                        let trimmed = value.trim();
                        if trimmed == default_skills || trimmed.is_empty() {
                            self.config.path_overrides.remove(agent.id);
                        } else {
                            self.config.path_overrides.insert(agent.id.into(), trimmed.into());
                        }
                    }
                    if let Some(value) = self.settings_draft.builtin_rules.get(agent.id) {
                        let trimmed = value.trim();
                        if trimmed == agent.global_rules {
                            self.config.rules_overrides.remove(agent.id);
                        } else {
                            self.config.rules_overrides.insert(agent.id.into(), trimmed.into());
                        }
                    }
                }
                for entry in &mut self.settings_draft.custom_agents {
                    entry.name = entry.name.trim().to_string();
                }
                self.config.custom_agents = self
                    .settings_draft
                    .custom_agents
                    .iter()
                    .filter(|item| !item.name.is_empty())
                    .cloned()
                    .collect();

                if let Err(exc) = self.config.save() {
                    self.last_error = Some(exc.to_string());
                    return;
                }
                self.sources = all_sources(&self.config);
                if self.source_filter != "all"
                    && !self.sources.iter().any(|s| s.id == self.source_filter)
                {
                    self.source_filter = "all".into();
                }
                self.settings_open = false;
                self.pending_scan = true;
                self.status = "设置已保存，正在重新扫描…".into();
            }
            SettingsAction::ResetSkills(agent_id) => {
                if let Some(agent) = BUILTIN_AGENTS.iter().find(|a| a.id == agent_id) {
                    let default_path = builtin_default_skills(agent);
                    self.settings_draft.builtin_skills.insert(agent_id, default_path);
                }
            }
            SettingsAction::ResetRules(agent_id) => {
                if let Some(agent) = BUILTIN_AGENTS.iter().find(|a| a.id == agent_id) {
                    self.settings_draft
                        .builtin_rules
                        .insert(agent_id, agent.global_rules.to_string());
                }
            }
            SettingsAction::BrowseBuiltinSkills(agent_id) => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    if let Some(slot) = self.settings_draft.builtin_skills.get_mut(&agent_id) {
                        append_or_set_path(slot, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::BrowseBuiltinRulesDir(agent_id) => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    if let Some(slot) = self.settings_draft.builtin_rules.get_mut(&agent_id) {
                        append_or_set_path(slot, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::BrowseBuiltinRulesFile(agent_id) => {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    if let Some(slot) = self.settings_draft.builtin_rules.get_mut(&agent_id) {
                        append_or_set_path(slot, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::AddProject => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    if self.config.add_project(&path.to_string_lossy()) {
                        let _ = self.config.save();
                        self.sources = all_sources(&self.config);
                        self.pending_scan = true;
                    }
                }
            }
            SettingsAction::RemoveProject(id) => {
                self.config.projects.retain(|item| item.id != id);
                if self.source_filter == id {
                    self.source_filter = "all".into();
                }
                let _ = self.config.save();
                self.sources = all_sources(&self.config);
                self.pending_scan = true;
            }
            SettingsAction::BrowseCustomDir => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    self.settings_draft.new_custom_path = path.to_string_lossy().into_owned();
                }
            }
            SettingsAction::AddCustomDir => {
                match self
                    .config
                    .add_custom(&self.settings_draft.new_custom_name, &self.settings_draft.new_custom_path)
                {
                    Ok(()) => {
                        self.settings_draft.new_custom_name.clear();
                        self.settings_draft.new_custom_path.clear();
                        let _ = self.config.save();
                        self.sources = all_sources(&self.config);
                        self.pending_scan = true;
                    }
                    Err(exc) => self.last_error = Some(exc.to_string()),
                }
            }
            SettingsAction::RemoveCustomDir(id) => {
                self.config.custom_sources.retain(|item| item.id != id);
                if self.source_filter == id {
                    self.source_filter = "all".into();
                }
                let _ = self.config.save();
                self.sources = all_sources(&self.config);
                self.pending_scan = true;
            }
            SettingsAction::BrowseNewAgentSkills => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    append_or_set_path(
                        &mut self.settings_draft.new_agent.skills_path,
                        &path.to_string_lossy(),
                    );
                }
            }
            SettingsAction::BrowseNewAgentRulesDir => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    append_or_set_path(
                        &mut self.settings_draft.new_agent.rules_path,
                        &path.to_string_lossy(),
                    );
                }
            }
            SettingsAction::BrowseNewAgentRulesFile => {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    append_or_set_path(
                        &mut self.settings_draft.new_agent.rules_path,
                        &path.to_string_lossy(),
                    );
                }
            }
            SettingsAction::AddCustomAgent => {
                match self.config.add_custom_agent(&self.settings_draft.new_agent) {
                    Ok(()) => {
                        self.settings_draft.new_agent = CustomAgentEntry::default();
                        self.settings_draft.custom_agents = self.config.custom_agents.clone();
                        let _ = self.config.save();
                        self.sources = all_sources(&self.config);
                        self.pending_scan = true;
                        self.last_error = None;
                        self.status = "已添加自定义 Agent".into();
                    }
                    Err(exc) => self.last_error = Some(exc.to_string()),
                }
            }
            SettingsAction::BrowseAgentSkills(id) => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    if let Some(agent) = self.settings_draft.custom_agents.iter_mut().find(|a| a.id == id) {
                        append_or_set_path(&mut agent.skills_path, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::BrowseAgentRulesDir(id) => {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    if let Some(agent) = self.settings_draft.custom_agents.iter_mut().find(|a| a.id == id) {
                        append_or_set_path(&mut agent.rules_path, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::BrowseAgentRulesFile(id) => {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    if let Some(agent) = self.settings_draft.custom_agents.iter_mut().find(|a| a.id == id) {
                        append_or_set_path(&mut agent.rules_path, &path.to_string_lossy());
                    }
                }
            }
            SettingsAction::RemoveCustomAgent(id) => {
                self.settings_draft.custom_agents.retain(|a| a.id != id);
                self.config.custom_agents.retain(|a| a.id != id);
                if self.source_filter == id {
                    self.source_filter = "all".into();
                }
                let _ = self.config.save();
                self.sources = all_sources(&self.config);
                self.pending_scan = true;
            }
        }
    }

    fn apply_action(&mut self, action: Action) {
        match action {
            Action::SetMode(mode) => {
                if self.mode != mode {
                    self.mode = mode;
                    self.refresh_selected_content();
                    self.save_ui_state();
                }
            }
            Action::SelectSource(id) => {
                self.source_filter = id;
                self.save_ui_state();
            }
            Action::SelectSkill(id) => self.select_skill(&id),
            Action::SelectRule(id) => self.select_rule(&id),
            Action::Refresh => self.start_scan(),
            Action::Settings(tab) => self.open_settings(tab),
            Action::OpenBackupDir => {
                match ensure_backup_dir().and_then(|path| open_path(&path).map_err(Into::into)) {
                    Ok(()) => self.status = "已打开备份目录".into(),
                    Err(exc) => self.last_error = Some(exc.to_string()),
                }
            }
            Action::BackupAll => match self.mode {
                Mode::Skills => {
                    let skills = self.visible_skills();
                    self.spawn_job("备份 Skills", move || {
                        let path = backup_skills(&skills)?;
                        Ok(JobResult::Message(format!("备份完成: {}", path.display()), false))
                    });
                }
                Mode::Rules => {
                    let rules = self.visible_rules();
                    self.spawn_job("备份 Rules", move || {
                        let path = backup_rules(&rules)?;
                        Ok(JobResult::Message(format!("备份完成: {}", path.display()), false))
                    });
                }
            },
            Action::Import => {
                self.import_mode = self.mode;
                self.import_path.clear();
                self.import_move = false;
                self.import_dest = 0;
                self.import_open = true;
            }
            Action::NewRule => {
                self.new_rule_name = "new-rule.md".into();
                self.new_rule_dest = 0;
                self.new_rule_content = "---\ntrigger: always_on\n---\n\n# 规则标题\n\n- 在这里编写规则内容\n".into();
                self.new_rule_open = true;
            }
            Action::SaveEditor => self.save_current_editor(),
            Action::BackupItem(item) => match item {
                TargetItem::Skill(skill) => {
                    self.spawn_job("备份 Skill", move || {
                        let path = backup_skill(&skill)?;
                        Ok(JobResult::Message(format!("备份完成: {}", path.display()), false))
                    });
                }
                TargetItem::Rule(rule) => {
                    self.spawn_job("备份 Rule", move || {
                        let path = backup_rule(&rule)?;
                        Ok(JobResult::Message(format!("备份完成: {}", path.display()), false))
                    });
                }
            },
            Action::CopyItem(item) => {
                self.modal_target = Some(item);
                self.copy_dest = 0;
                self.copy_open = true;
            }
            Action::ExportItem(item) => {
                let default_name = format!("{}.zip", item.name());
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&default_name)
                    .add_filter("ZIP 压缩包", &["zip"])
                    .save_file()
                {
                    match item {
                        TargetItem::Skill(skill) => {
                            self.spawn_job("导出 Skill", move || {
                                export_skill(&skill, &path)?;
                                Ok(JobResult::Message(format!("已导出: {}", path.display()), false))
                            });
                        }
                        TargetItem::Rule(rule) => {
                            self.spawn_job("导出 Rule", move || {
                                export_rule(&rule, &path)?;
                                Ok(JobResult::Message(format!("已导出: {}", path.display()), false))
                            });
                        }
                    }
                }
            }
            Action::OpenFolder(item) => {
                let target = match &item {
                    TargetItem::Skill(skill) => skill.path.clone(),
                    TargetItem::Rule(rule) => rule
                        .path
                        .parent()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| rule.path.clone()),
                };
                if let Err(exc) = open_path(&target) {
                    self.last_error = Some(exc.to_string());
                }
            }
            Action::OpenExternalFile(item) => {
                let file = match &item {
                    TargetItem::Skill(skill) => skill.skill_file().unwrap_or_else(|| skill.path.clone()),
                    TargetItem::Rule(rule) => rule.path.clone(),
                };
                if let Err(exc) = open_path(&file) {
                    self.last_error = Some(exc.to_string());
                }
            }
            Action::CopyPath(path) => {
                let text = path.to_string_lossy().into_owned();
                self.ctx.copy_text(text.clone());
                self.status = format!("已复制路径: {text}");
            }
            Action::ToggleItem(item) => match item {
                TargetItem::Skill(skill) => {
                    let disabled = !skill.disabled;
                    self.spawn_job("切换状态", move || {
                        set_skill_disabled(&skill, disabled)?;
                        Ok(JobResult::Message(
                            if disabled { "Skill 已停用".into() } else { "Skill 已启用".into() },
                            true,
                        ))
                    });
                }
                TargetItem::Rule(rule) => {
                    let disabled = !rule.disabled;
                    self.spawn_job("切换状态", move || {
                        set_rule_disabled(&rule, disabled)?;
                        Ok(JobResult::Message(
                            if disabled { "Rule 已停用".into() } else { "Rule 已启用".into() },
                            true,
                        ))
                    });
                }
            },
            Action::RenameItem(item) => {
                let base = strip_disabled_suffix(item.folder_or_file_name()).to_string();
                self.rename_value = base;
                self.modal_target = Some(item);
                self.rename_open = true;
            }
            Action::DeleteItem(item) => {
                self.modal_target = Some(item);
                self.delete_open = true;
            }
        }
    }

    fn poll_jobs(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.job {
            match job.receiver.try_recv() {
                Ok(result) => {
                    let label = job.label.clone();
                    self.job = None;
                    match result {
                        Ok(JobResult::Scan(result)) => self.apply_scan(result),
                        Ok(JobResult::Message(message, rescan)) => {
                            self.status = format!("{label}完成 · {message}");
                            self.last_error = None;
                            if rescan {
                                self.pending_scan = true;
                            }
                        }
                        Err(exc) => {
                            self.status = format!("{label}失败");
                            self.last_error = Some(exc.to_string());
                        }
                    }
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
                Err(TryRecvError::Disconnected) => {
                    let label = self.job.as_ref().map(|job| job.label.clone()).unwrap_or_default();
                    self.job = None;
                    self.status = format!("{label}已中断");
                    self.last_error = Some("后台任务意外中断".into());
                }
            }
        }
        if self.pending_scan && self.job.is_none() {
            self.pending_scan = false;
            self.start_scan();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut refresh = false;
        let mut focus_search = false;
        let mut save = false;
        let mut close_modal = false;

        ctx.input(|input| {
            if input.key_pressed(Key::F5) || (input.modifiers.ctrl && input.key_pressed(Key::R)) {
                refresh = true;
            }
            if input.modifiers.ctrl && input.key_pressed(Key::F) {
                focus_search = true;
            }
            if input.modifiers.ctrl && input.key_pressed(Key::S) {
                save = true;
            }
            if input.key_pressed(Key::Escape) {
                close_modal = true;
            }
        });

        if refresh {
            self.start_scan();
        }
        if focus_search {
            self.focus_search = true;
        }
        if save && self.editor_dirty && self.preview_edit_mode {
            self.save_current_editor();
        }
        if close_modal {
            self.settings_open = false;
            self.import_open = false;
            self.new_rule_open = false;
            self.copy_open = false;
            self.rename_open = false;
            self.delete_open = false;
        }
    }
}

impl eframe::App for SkillManagerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_jobs(ctx);
        self.handle_shortcuts(ctx);
        // 严禁把面板包在外层 CentralPanel 中；所有 Top/Bottom/Side 面板必须在 CentralPanel 之前注册，
        // 否则 CentralPanel 会占满整个区域并在底层拦截右侧面板的滚轮事件。
        self.render_ui(ctx);
    }
}

impl SkillManagerApp {
    fn render_ui(&mut self, ctx: &egui::Context) {
        let mut action: Option<Action> = None;
        let palette = self.palette();

        // 1. 顶部工具栏
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("SkillManager").size(22.0).strong().color(palette.text_primary));
                    ui.add_space(4.0);

                    // 模式切换：Skills / Rules
                    let skills_active = self.mode == Mode::Skills;
                    let rules_active = self.mode == Mode::Rules;
                    if mode_tab_button(
                        ui,
                        format!("Skills ({})", self.skills.len()),
                        skills_active,
                        palette,
                    )
                    .clicked()
                    {
                        action = Some(Action::SetMode(Mode::Skills));
                    }
                    if mode_tab_button(
                        ui,
                        format!("Rules ({})", self.rules.len()),
                        rules_active,
                        palette,
                    )
                    .clicked()
                    {
                        action = Some(Action::SetMode(Mode::Rules));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // 缩放与主题快捷按钮
                        if ui
                            .button(if self.config.dark_mode { "☀ 浅色" } else { "🌙 深色" })
                            .on_hover_text("切换深色/浅色主题")
                            .clicked()
                        {
                            self.toggle_theme();
                        }
                        if ui.button("A+").on_hover_text("放大界面字体").clicked() {
                            self.set_zoom(self.config.ui_scale + 0.1);
                        }
                        ui.label(
                            RichText::new(format!("{}%", (self.config.ui_scale * 100.0).round() as i32))
                                .size(13.0)
                                .color(palette.text_secondary),
                        );
                        if ui.button("A-").on_hover_text("缩小界面字体").clicked() {
                            self.set_zoom(self.config.ui_scale - 0.1);
                        }
                        ui.separator();
                        if ui
                            .button("设置")
                            .on_hover_text("配置自定义 Agent、Skills/Rules 路径与界面缩放")
                            .clicked()
                        {
                            action = Some(Action::Settings(SettingsTab::CustomAgents));
                        }
                        if ui
                            .button("备份目录")
                            .on_hover_text("打开本地备份文件夹 (skill-backup)")
                            .clicked()
                        {
                            action = Some(Action::OpenBackupDir);
                        }
                        if ui
                            .button("备份列表")
                            .on_hover_text("将当前筛选结果打包备份为 ZIP")
                            .clicked()
                        {
                            action = Some(Action::BackupAll);
                        }
                        if self.mode == Mode::Rules && ui.button("新建 Rule").clicked() {
                            action = Some(Action::NewRule);
                        }
                        let import_label = if self.mode == Mode::Skills {
                            "导入 Skill"
                        } else {
                            "导入 Rule"
                        };
                        if ui.button(import_label).clicked() {
                            action = Some(Action::Import);
                        }
                        if ui.button("刷新 (F5)").clicked() {
                            action = Some(Action::Refresh);
                        }
                    });
                });
            });

        // 2. 底部状态栏（必须在 CentralPanel 之前）
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::symmetric(14, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(job) = &self.job {
                        ui.spinner();
                        ui.label(RichText::new(format!("{}…", job.label)).size(13.5));
                    } else {
                        ui.label(RichText::new("就绪").size(13.5).color(palette.ok));
                    }
                    ui.separator();
                    ui.label(RichText::new(&self.status).size(13.5).color(palette.text_secondary));
                    if let Some(error) = self.last_error.clone() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("✕").on_hover_text("清除提示").clicked() {
                                self.last_error = None;
                            }
                            ui.label(RichText::new(error).color(palette.danger).size(13.5));
                        });
                    }
                });
            });

        // 3. 左侧来源导航栏（必须在 CentralPanel 之前）
        egui::SidePanel::left("sources")
            .default_width(224.0)
            .min_width(175.0)
            .max_width(320.0)
            .resizable(true)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("扫描来源");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("+ Agent").on_hover_text("添加自定义 Agent（Skills & Rules 位置）").clicked() {
                            action = Some(Action::Settings(SettingsTab::CustomAgents));
                        }
                    });
                });
                ui.label(
                    RichText::new("内置 Agent / 自定义 Agent / 项目 / 目录")
                        .size(13.0)
                        .color(palette.text_secondary),
                );
                if ui
                    .checkbox(&mut self.config.hide_empty_sources, "仅显示有内容的来源")
                    .changed()
                {
                    let _ = self.config.save();
                }
                ui.add_space(4.0);
                ui.separator();

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt("source_list")
                    .show(ui, |ui| {
                        let total_for_mode = match self.mode {
                            Mode::Skills => self.skills.len(),
                            Mode::Rules => self.rules.len(),
                        };
                        if ui
                            .add(egui::SelectableLabel::new(
                                self.source_filter == "all",
                                RichText::new(format!(
                                    "全部 {}  ({total_for_mode})",
                                    if self.mode == Mode::Skills { "Skills" } else { "Rules" }
                                ))
                                .size(14.5)
                                .strong(),
                            ))
                            .clicked()
                        {
                            action = Some(Action::SelectSource("all".into()));
                        }
                        ui.separator();

                        for source in &self.sources {
                            let s_count = self.skill_counts.get(&source.id).copied().unwrap_or(0);
                            let r_count = self.rule_counts.get(&source.id).copied().unwrap_or(0);
                            let active_count = match self.mode {
                                Mode::Skills => s_count,
                                Mode::Rules => r_count,
                            };
                            let is_selected = self.source_filter == source.id;
                            if self.config.hide_empty_sources
                                && !is_selected
                                && s_count == 0
                                && r_count == 0
                                && source.kind == SourceKind::Global
                            {
                                continue;
                            }
                            let tag = match source.kind {
                                SourceKind::Agent => " [自定义]",
                                SourceKind::Project => " [项目]",
                                SourceKind::Custom => " [目录]",
                                SourceKind::Global => "",
                            };
                            let label = format!("{}{}  ({active_count})", source.name, tag);
                            let resp = ui.add(egui::SelectableLabel::new(
                                is_selected,
                                RichText::new(label).size(14.0),
                            ));
                            if resp.clicked() {
                                action = Some(Action::SelectSource(source.id.clone()));
                            }
                            resp.on_hover_text(format!(
                                "{} · Skills: {} · Rules: {}",
                                source.scope_label(),
                                s_count,
                                r_count
                            ));
                        }
                    });
            });

        // 4. 右侧详情栏（必须在 CentralPanel 之前注册！）
        let right_max = (ctx.screen_rect().width() - 480.0).clamp(360.0, 820.0);
        egui::SidePanel::right("detail")
            .default_width(450.0)
            .min_width(300.0)
            .max_width(right_max)
            .resizable(true)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.render_detail_panel(ui, palette, &mut action);
            });

        // 5. 中间主列表区（CentralPanel 必须是最后一个面板！）
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(palette.panel_bg)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.render_center_panel(ui, palette, &mut action);
            });

        // 弹窗层
        self.render_settings(ctx, palette);
        self.render_import(ctx);
        self.render_new_rule(ctx);
        self.render_copy(ctx);
        self.render_rename(ctx);
        self.render_delete(ctx, palette);

        if let Some(action) = action {
            self.apply_action(action);
        }
    }

    fn render_center_panel(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        action: &mut Option<Action>,
    ) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        // 搜索与筛选行
        let search_width = (ui.available_width() - 330.0).clamp(150.0, 280.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("搜索").size(14.5).strong());
            let search_resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(search_width)
                    .hint_text("名称、描述、Agent、内容… (Ctrl+F)"),
            );
            if self.focus_search {
                search_resp.request_focus();
                self.focus_search = false;
            }
            if !self.search.is_empty() && ui.small_button("清空").clicked() {
                self.search.clear();
            }

            egui::ComboBox::from_id_salt("filter_combo")
                .selected_text(self.filter.label(self.mode))
                .width(135.0)
                .show_ui(ui, |ui| {
                    for filter in [
                        Filter::All,
                        Filter::Enabled,
                        Filter::Disabled,
                        Filter::Duplicate,
                        Filter::Error,
                    ] {
                        if ui
                            .selectable_value(&mut self.filter, filter, filter.label(self.mode))
                            .clicked()
                        {
                            self.save_ui_state();
                        }
                    }
                });

            egui::ComboBox::from_id_salt("sort_combo")
                .selected_text(self.sort.label())
                .width(135.0)
                .show_ui(ui, |ui| {
                    for sort in [Sort::Name, Sort::Agent, Sort::Modified, Sort::Size] {
                        if ui.selectable_value(&mut self.sort, sort, sort.label()).clicked() {
                            self.save_ui_state();
                        }
                    }
                });
        });

        ui.add_space(10.0);

        match self.mode {
            Mode::Skills => {
                let visible = self.visible_skills();
                let enabled = self
                    .skills
                    .iter()
                    .filter(|skill| !skill.disabled && skill.error.is_empty())
                    .count();
                let agents: HashSet<&str> = self.skills.iter().map(|s| s.agent_name.as_str()).collect();
                let total_size: u64 = self.skills.iter().map(|s| s.size_bytes).sum();
                render_stats_row(
                    ui,
                    palette,
                    [
                        ("SKILLS", self.skills.len().to_string(), "已发现"),
                        ("启用中", enabled.to_string(), "可直接使用"),
                        ("AGENTS", agents.len().to_string(), "覆盖来源"),
                        ("总大小", format_size(total_size), "本地文件"),
                    ],
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.heading("Skills 列表");
                    ui.label(
                        RichText::new(format!("显示 {} 个 · 右键卡片可快捷操作", visible.len()))
                            .size(13.5)
                            .color(palette.text_secondary),
                    );
                });
                ui.add_space(6.0);

                if visible.is_empty() {
                    empty_state(
                        ui,
                        palette,
                        "没有符合条件的 Skill",
                        "可尝试清空搜索、切换筛选条件，或在「目录与 Agent 设置」中添加自定义路径。",
                    );
                } else {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .id_salt("skill_list")
                        .show(ui, |ui| {
                            for skill in visible {
                                let selected = self
                                    .selected_skill
                                    .as_ref()
                                    .map(|item| item.id == skill.id)
                                    .unwrap_or(false);
                                let duplicate = self.duplicate_skill_names.contains(&skill.name_key());
                                let item = TargetItem::Skill(skill.clone());
                                let desc = if skill.description.is_empty() {
                                    "（暂无描述）".to_string()
                                } else {
                                    truncate(&skill.description, 150)
                                };
                                let subtitle = format!(
                                    "{} · {} · {}",
                                    skill.agent_name, skill.scope, skill.folder_name
                                );
                                let clicked = render_item_card(
                                    ui,
                                    palette,
                                    &skill.id,
                                    &skill.name,
                                    &subtitle,
                                    &desc,
                                    skill.status_label(),
                                    skill.disabled,
                                    &skill.error,
                                    duplicate,
                                    skill.size_bytes,
                                    skill.modified_at,
                                    selected,
                                    &item,
                                    action,
                                );
                                if clicked {
                                    *action = Some(Action::SelectSkill(skill.id));
                                }
                            }
                        });
                }
            }
            Mode::Rules => {
                let visible = self.visible_rules();
                let enabled = self
                    .rules
                    .iter()
                    .filter(|rule| !rule.disabled && rule.error.is_empty())
                    .count();
                let agents: HashSet<&str> = self.rules.iter().map(|r| r.agent_name.as_str()).collect();
                let total_size: u64 = self.rules.iter().map(|r| r.size_bytes).sum();
                render_stats_row(
                    ui,
                    palette,
                    [
                        ("RULES", self.rules.len().to_string(), "已发现"),
                        ("启用中", enabled.to_string(), "已生效规则"),
                        ("AGENTS", agents.len().to_string(), "覆盖来源"),
                        ("总大小", format_size(total_size), "规则文件"),
                    ],
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.heading("Rules 列表");
                    ui.label(
                        RichText::new(format!("显示 {} 个 · 右键卡片可快捷操作", visible.len()))
                            .size(13.5)
                            .color(palette.text_secondary),
                    );
                });
                ui.add_space(6.0);

                if visible.is_empty() {
                    empty_state(
                        ui,
                        palette,
                        "没有符合条件的 Rule",
                        "支持 CLAUDE.md / GEMINI.md / AGENTS.md / .cursor/rules 等，可在设置中添加自定义 Agent 的 Rules 位置。",
                    );
                } else {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .id_salt("rule_list")
                        .show(ui, |ui| {
                            for rule in visible {
                                let selected = self
                                    .selected_rule
                                    .as_ref()
                                    .map(|item| item.id == rule.id)
                                    .unwrap_or(false);
                                let duplicate = self.duplicate_rule_names.contains(&rule.name_key());
                                let item = TargetItem::Rule(rule.clone());
                                let trigger = rule.trigger_summary();
                                let desc = if !trigger.is_empty() && !rule.description.is_empty() {
                                    format!("[{trigger}]  {}", truncate(&rule.description, 120))
                                } else if !trigger.is_empty() {
                                    format!("[{trigger}]")
                                } else if !rule.description.is_empty() {
                                    truncate(&rule.description, 150)
                                } else {
                                    "（暂无内容摘要）".to_string()
                                };
                                let subtitle = format!(
                                    "{} · {} · {} · {}",
                                    rule.agent_name, rule.scope, rule.kind_label, rule.file_name
                                );
                                let clicked = render_item_card(
                                    ui,
                                    palette,
                                    &rule.id,
                                    &rule.name,
                                    &subtitle,
                                    &desc,
                                    rule.status_label(),
                                    rule.disabled,
                                    &rule.error,
                                    duplicate,
                                    rule.size_bytes,
                                    rule.modified_at,
                                    selected,
                                    &item,
                                    action,
                                );
                                if clicked {
                                    *action = Some(Action::SelectRule(rule.id));
                                }
                            }
                        });
                }
            }
        }
    }

    fn render_detail_panel(
        &mut self,
        ui: &mut Ui,
        palette: Palette,
        action: &mut Option<Action>,
    ) {
        // 强制右侧所有文本自动换行或截断，避免长行撑开 SidePanel 导致无法往回拖窄
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let Some(item) = self.active_target() else {
            ui.heading(format!("{} 详情", self.mode.item_noun()));
            ui.separator();
            ui.vertical_centered(|ui| {
                ui.add_space(90.0);
                ui.label(
                    RichText::new(format!("从左侧选择一个 {} 查看详情", self.mode.item_noun()))
                        .size(16.0)
                        .color(palette.text_secondary),
                );
            });
            return;
        };

        // 顶部固定区（不随预览内容滚走，随时可以点击操作按钮）
        ui.horizontal(|ui| {
            let total = ui.available_width();
            let spacing = ui.spacing().item_spacing.x;
            let right_w = 78.0_f32.min((total * 0.4).max(40.0));
            let left_w = (total - right_w - spacing).max(20.0);
            let row_h = ui.spacing().interact_size.y;

            ui.allocate_ui_with_layout(
                egui::vec2(left_w, row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(item.name()).size(20.0).strong()).truncate(),
                    );
                },
            );

            ui.allocate_ui_with_layout(
                egui::vec2(right_w, row_h),
                Layout::right_to_left(Align::Center),
                |ui| {
                    let (status_text, status_color) = match &item {
                        TargetItem::Skill(s) => (
                            s.status_label(),
                            if !s.error.is_empty() {
                                palette.danger
                            } else if s.disabled {
                                palette.warn
                            } else {
                                palette.ok
                            },
                        ),
                        TargetItem::Rule(r) => (
                            r.status_label(),
                            if !r.error.is_empty() {
                                palette.danger
                            } else if r.disabled {
                                palette.warn
                            } else {
                                palette.ok
                            },
                        ),
                    };
                    pill_badge(ui, status_text, status_color);
                },
            );
        });

        ui.add_space(4.0);

        match &item {
            TargetItem::Skill(skill) => {
                if !skill.description.is_empty() {
                    wrap_anywhere_label(
                        ui,
                        &skill.description,
                        14.5,
                        FontFamily::Proportional,
                        palette.text_secondary,
                    );
                    ui.add_space(4.0);
                }
                ui.horizontal_wrapped(|ui| {
                    pill_badge(ui, &skill.agent_name, palette.accent);
                    pill_badge(ui, skill.scope, palette.info);
                    pill_badge(
                        ui,
                        &format!("{} 个文件 · {}", skill.file_count, format_size(skill.size_bytes)),
                        palette.text_secondary,
                    );
                    if self.duplicate_skill_names.contains(&skill.name_key()) {
                        pill_badge(ui, "存在同名 Skill", palette.warn);
                    }
                });
                wrap_anywhere_label(
                    ui,
                    &format!(
                        "来源: {}  ·  修改: {}",
                        skill.source_name,
                        skill.modified_at.format("%Y-%m-%d %H:%M")
                    ),
                    13.0,
                    FontFamily::Proportional,
                    palette.text_secondary,
                );
            }
            TargetItem::Rule(rule) => {
                if !rule.description.is_empty() {
                    wrap_anywhere_label(
                        ui,
                        &rule.description,
                        14.5,
                        FontFamily::Proportional,
                        palette.text_secondary,
                    );
                    ui.add_space(4.0);
                }
                ui.horizontal_wrapped(|ui| {
                    pill_badge(ui, &rule.agent_name, palette.accent);
                    pill_badge(ui, rule.scope, palette.info);
                    pill_badge(ui, rule.kind_label, palette.text_secondary);
                    pill_badge(ui, &format_size(rule.size_bytes), palette.text_secondary);
                    if self.duplicate_rule_names.contains(&rule.name_key()) {
                        pill_badge(ui, "存在同名 Rule", palette.warn);
                    }
                });
                wrap_anywhere_label(
                    ui,
                    &format!(
                        "来源: {}  ·  修改: {}",
                        rule.source_name,
                        rule.modified_at.format("%Y-%m-%d %H:%M")
                    ),
                    13.0,
                    FontFamily::Proportional,
                    palette.text_secondary,
                );
            }
        }
        if let Some(path_str) = item.path().to_str() {
            ui.horizontal(|ui| {
                let total = ui.available_width();
                let spacing = ui.spacing().item_spacing.x;
                let right_w = 86.0_f32.min((total * 0.45).max(50.0));
                let left_w = (total - right_w - spacing).max(20.0);
                let row_h = 24.0;

                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, row_h),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(path_str).size(12.5).color(palette.text_secondary),
                            )
                            .truncate(),
                        );
                    },
                );

                ui.allocate_ui_with_layout(
                    egui::vec2(right_w, row_h),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        if ui.small_button("复制路径").clicked() {
                            *action = Some(Action::CopyPath(item.path().clone()));
                        }
                    },
                );
            });
        }

        ui.add_space(4.0);
        // 固定操作按钮栏
        ui.horizontal_wrapped(|ui| {
            let toggle_text = if item.disabled() { "启用" } else { "停用" };
            if ui.button(toggle_text).clicked() {
                *action = Some(Action::ToggleItem(item.clone()));
            }
            if ui.button("打开文件夹").clicked() {
                *action = Some(Action::OpenFolder(item.clone()));
            }
            if ui.button("外部打开").clicked() {
                *action = Some(Action::OpenExternalFile(item.clone()));
            }
            if ui.button("复制到…").clicked() {
                *action = Some(Action::CopyItem(item.clone()));
            }
            if ui.button("备份").clicked() {
                *action = Some(Action::BackupItem(item.clone()));
            }
            if ui.button("导出 ZIP").clicked() {
                *action = Some(Action::ExportItem(item.clone()));
            }
            if ui.button("重命名").clicked() {
                *action = Some(Action::RenameItem(item.clone()));
            }
            if ui
                .button(RichText::new("删除").color(palette.danger))
                .clicked()
            {
                *action = Some(Action::DeleteItem(item.clone()));
            }
        });

        ui.separator();

        // 预览 / 编辑切换栏
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.preview_edit_mode, RichText::new("排版预览").size(14.5))
                .clicked()
            {
                self.preview_edit_mode = false;
            }
            if ui
                .selectable_label(self.preview_edit_mode, RichText::new("源码编辑").size(14.5))
                .clicked()
            {
                self.preview_edit_mode = true;
            }
            if self.preview_edit_mode && self.editor_dirty {
                if ui
                    .button(RichText::new("保存修改 (Ctrl+S)").color(palette.ok).strong())
                    .clicked()
                {
                    *action = Some(Action::SaveEditor);
                }
                if ui.button("还原").clicked() {
                    self.refresh_selected_content();
                }
                ui.label(RichText::new("● 未保存").size(13.0).color(palette.warn));
            }
            if ui.small_button("复制全文").clicked() {
                self.ctx.copy_text(self.editor_text.clone());
                self.status = "已复制文档全文到剪贴板".into();
            }
        });

        ui.add_space(4.0);

        // 下方独立滚动区：使用 ScrollArea::both 确保任何长行/编辑器内容都不会反过来撑宽右侧栏
        let scroll_id = match self.mode {
            Mode::Skills => "skill_detail_scroll",
            Mode::Rules => "rule_detail_scroll",
        };
        ScrollArea::both()
            .id_salt(scroll_id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let TargetItem::Skill(_) = &item {
                    egui::CollapsingHeader::new(
                        RichText::new(format!("文件树 ({})", self.selected_files.len())).size(14.5),
                    )
                    .default_open(false)
                    .show(ui, |ui| {
                        for file in &self.selected_files {
                            let prefix = if file.is_dir { "📁" } else { "📄" };
                            wrap_anywhere_label(
                                ui,
                                &format!("{prefix} {}  ({})", file.relative, format_size(file.size)),
                                13.5,
                                FontFamily::Proportional,
                                palette.text_secondary,
                            );
                        }
                    });
                    ui.add_space(6.0);
                }

                if self.preview_edit_mode {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut self.editor_text)
                            .font(TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .desired_rows(26),
                    );
                    if resp.changed() {
                        self.editor_dirty = true;
                    }
                } else {
                    let (metadata, body) = match &item {
                        TargetItem::Skill(s) => (&s.metadata, s.body_text.as_str()),
                        TargetItem::Rule(r) => (&r.metadata, r.body_text.as_str()),
                    };
                    if !metadata.is_empty() {
                        egui::Frame::new()
                            .fill(palette.card_bg)
                            .stroke(Stroke::new(1.0_f32, palette.card_border))
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.set_max_width(ui.available_width());
                                ui.label(
                                    RichText::new("Frontmatter 元数据")
                                        .size(13.5)
                                        .strong()
                                        .color(palette.accent),
                                );
                                ui.add_space(4.0);
                                for (key, value) in metadata {
                                    ui.horizontal_top(|ui| {
                                        ui.add_sized(
                                            [88.0, 20.0],
                                            egui::Label::new(
                                                RichText::new(key)
                                                    .size(13.5)
                                                    .strong()
                                                    .color(palette.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                        wrap_anywhere_label(
                                            ui,
                                            value,
                                            13.5,
                                            FontFamily::Proportional,
                                            palette.text_primary,
                                        );
                                    });
                                }
                            });
                        ui.add_space(10.0);
                    }

                    let preview_source = if body.trim().is_empty() {
                        self.editor_text.as_str()
                    } else {
                        body
                    };
                    render_markdown(ui, preview_source, palette);
                }
                ui.add_space(16.0);
            });
    }
}

impl SkillManagerApp {
    fn render_settings(&mut self, ctx: &egui::Context, palette: Palette) {
        if !self.settings_open {
            return;
        }
        let mut action: Option<SettingsAction> = None;
        let mut open = self.settings_open;
        let mut close_clicked = false;

        egui::Window::new("目录与 Agent 设置")
            .open(&mut open)
            .default_size([920.0, 660.0])
            .min_width(720.0)
            .min_height(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::CustomAgents,
                        RichText::new("自定义 Agent").size(14.5),
                    );
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::BuiltinAgents,
                        RichText::new("内置 Agent 路径").size(14.5),
                    );
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::ProjectsAndDirs,
                        RichText::new("项目与通用目录").size(14.5),
                    );
                    ui.selectable_value(
                        &mut self.settings_tab,
                        SettingsTab::Appearance,
                        RichText::new("外观与可读性").size(14.5),
                    );
                });
                ui.separator();

                ScrollArea::vertical()
                    .max_height(490.0)
                    .auto_shrink([false, false])
                    .id_salt("settings_scroll")
                    .show(ui, |ui| match self.settings_tab {
                        SettingsTab::CustomAgents => {
                            egui::Frame::new()
                                .fill(palette.card_bg)
                                .stroke(Stroke::new(1.0_f32, palette.card_border))
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("添加自定义 Agent（可同时指定 Skills 和 Rules 位置）")
                                            .size(16.0)
                                            .strong(),
                                    );
                                    ui.label(
                                        RichText::new("多个路径可用分号 `;` 分隔；Rules 位置可以是单个文件（如 MYAGENT.md）或整个目录。")
                                            .size(13.0)
                                            .color(palette.text_secondary),
                                    );
                                    ui.add_space(8.0);

                                    egui::Grid::new("new_agent_grid")
                                        .num_columns(3)
                                        .spacing([10.0, 8.0])
                                        .show(ui, |ui| {
                                            ui.label("Agent 名称 *");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.settings_draft.new_agent.name)
                                                    .desired_width(480.0)
                                                    .hint_text("例如：MyAgent / Factory Droid"),
                                            );
                                            ui.label("");
                                            ui.end_row();

                                            ui.label("用户级 Skills 目录");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.settings_draft.new_agent.skills_path,
                                                )
                                                .desired_width(480.0)
                                                .hint_text("例如：~/.myagent/skills"),
                                            );
                                            if ui.button("选择目录").clicked() {
                                                action = Some(SettingsAction::BrowseNewAgentSkills);
                                            }
                                            ui.end_row();

                                            ui.label("用户级 Rules 位置");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.settings_draft.new_agent.rules_path,
                                                )
                                                .desired_width(480.0)
                                                .hint_text("例如：~/.myagent/rules;~/.myagent/MYAGENT.md"),
                                            );
                                            ui.horizontal(|ui| {
                                                if ui.button("选目录").clicked() {
                                                    action = Some(SettingsAction::BrowseNewAgentRulesDir);
                                                }
                                                if ui.button("选文件").clicked() {
                                                    action = Some(SettingsAction::BrowseNewAgentRulesFile);
                                                }
                                            });
                                            ui.end_row();

                                            ui.label("项目级 Skills 相对路径");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.settings_draft.new_agent.project_skills,
                                                )
                                                .desired_width(480.0)
                                                .hint_text("可选，例如：.myagent/skills"),
                                            );
                                            ui.label("");
                                            ui.end_row();

                                            ui.label("项目级 Rules 相对路径");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.settings_draft.new_agent.project_rules,
                                                )
                                                .desired_width(480.0)
                                                .hint_text("可选，例如：.myagent/rules;MYAGENT.md"),
                                            );
                                            ui.label("");
                                            ui.end_row();

                                            ui.label("备注");
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.settings_draft.new_agent.note)
                                                    .desired_width(480.0)
                                                    .hint_text("可选"),
                                            );
                                            if ui
                                                .button(RichText::new("添加 Agent").color(palette.ok).strong())
                                                .clicked()
                                            {
                                                action = Some(SettingsAction::AddCustomAgent);
                                            }
                                            ui.end_row();
                                        });
                                });

                            ui.add_space(12.0);
                            ui.heading(format!(
                                "已添加的自定义 Agent ({})",
                                self.settings_draft.custom_agents.len()
                            ));
                            ui.add_space(6.0);

                            if self.settings_draft.custom_agents.is_empty() {
                                ui.label(
                                    RichText::new("暂无自定义 Agent，可在上方表单添加。")
                                        .size(14.0)
                                        .color(palette.text_secondary),
                                );
                            } else {
                                for agent in &mut self.settings_draft.custom_agents {
                                    let id = agent.id.clone();
                                    ui.push_id(&id, |ui| {
                                        egui::Frame::new()
                                            .fill(palette.card_bg)
                                            .stroke(Stroke::new(1.0_f32, palette.card_border))
                                            .corner_radius(8.0)
                                            .inner_margin(egui::Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label("名称");
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.name)
                                                            .desired_width(240.0),
                                                    );
                                                    ui.label("备注");
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.note)
                                                            .desired_width(320.0),
                                                    );
                                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                        if ui
                                                            .button(RichText::new("移除").color(palette.danger))
                                                            .clicked()
                                                        {
                                                            action = Some(SettingsAction::RemoveCustomAgent(id.clone()));
                                                        }
                                                    });
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([120.0, 22.0], egui::Label::new("用户级 Skills"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.skills_path)
                                                            .desired_width(540.0),
                                                    );
                                                    if ui.button("选目录").clicked() {
                                                        action = Some(SettingsAction::BrowseAgentSkills(id.clone()));
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([120.0, 22.0], egui::Label::new("用户级 Rules"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.rules_path)
                                                            .desired_width(470.0),
                                                    );
                                                    if ui.button("选目录").clicked() {
                                                        action = Some(SettingsAction::BrowseAgentRulesDir(id.clone()));
                                                    }
                                                    if ui.button("选文件").clicked() {
                                                        action = Some(SettingsAction::BrowseAgentRulesFile(id.clone()));
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([120.0, 22.0], egui::Label::new("项目级 Skills"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.project_skills)
                                                            .desired_width(240.0),
                                                    );
                                                    ui.label("项目级 Rules");
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut agent.project_rules)
                                                            .desired_width(240.0),
                                                    );
                                                });
                                            });
                                        ui.add_space(6.0);
                                    });
                                }
                            }
                        }
                        SettingsTab::BuiltinAgents => {
                            ui.horizontal(|ui| {
                                ui.label("筛选 Agent");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.settings_draft.builtin_filter)
                                        .desired_width(300.0)
                                        .hint_text("输入 Agent 名称或路径关键字…"),
                                );
                                ui.label(
                                    RichText::new("可同时覆盖内置 Agent 的 Skills 目录和 Rules 位置（`;` 分隔）")
                                        .size(13.0)
                                        .color(palette.text_secondary),
                                );
                            });
                            ui.separator();
                            let query = self.settings_draft.builtin_filter.trim().to_lowercase();
                            for agent in BUILTIN_AGENTS {
                                if !query.is_empty()
                                    && !agent.name.to_lowercase().contains(&query)
                                    && !agent.note.to_lowercase().contains(&query)
                                {
                                    continue;
                                }
                                ui.push_id(agent.id, |ui| {
                                    egui::Frame::new()
                                        .fill(palette.card_bg)
                                        .stroke(Stroke::new(1.0_f32, palette.card_border))
                                        .corner_radius(8.0)
                                        .inner_margin(egui::Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(agent.name).size(15.5).strong());
                                                ui.label(
                                                    RichText::new(agent.note)
                                                        .size(13.0)
                                                        .color(palette.text_secondary),
                                                );
                                            });
                                            if let Some(skills_val) = self.settings_draft.builtin_skills.get_mut(agent.id) {
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([80.0, 22.0], egui::Label::new("Skills"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(skills_val).desired_width(540.0),
                                                    );
                                                    if ui.button("选目录").clicked() {
                                                        action = Some(SettingsAction::BrowseBuiltinSkills(agent.id.into()));
                                                    }
                                                    if ui.button("恢复默认").clicked() {
                                                        action = Some(SettingsAction::ResetSkills(agent.id.into()));
                                                    }
                                                });
                                            }
                                            if let Some(rules_val) = self.settings_draft.builtin_rules.get_mut(agent.id) {
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([80.0, 22.0], egui::Label::new("Rules"));
                                                    ui.add(
                                                        egui::TextEdit::singleline(rules_val)
                                                            .desired_width(470.0)
                                                            .hint_text("支持文件或目录，多个用 ; 分隔"),
                                                    );
                                                    if ui.button("选目录").clicked() {
                                                        action = Some(SettingsAction::BrowseBuiltinRulesDir(agent.id.into()));
                                                    }
                                                    if ui.button("选文件").clicked() {
                                                        action = Some(SettingsAction::BrowseBuiltinRulesFile(agent.id.into()));
                                                    }
                                                    if ui.button("恢复默认").clicked() {
                                                        action = Some(SettingsAction::ResetRules(agent.id.into()));
                                                    }
                                                });
                                            }
                                        });
                                    ui.add_space(6.0);
                                });
                            }
                        }
                        SettingsTab::ProjectsAndDirs => {
                            ui.heading("项目目录（自动发现项目级 Skills 与 Rules）");
                            ui.horizontal(|ui| {
                                if ui.button("选择项目文件夹").clicked() {
                                    action = Some(SettingsAction::AddProject);
                                }
                                ui.label(
                                    RichText::new("会自动扫描项目下的 .claude/.codex/.agents/.cursor 等 Skills 与 Rules")
                                        .size(13.0)
                                        .color(palette.text_secondary),
                                );
                            });
                            ui.add_space(6.0);
                            for project in &self.config.projects {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&project.name).strong());
                                    ui.label(RichText::new(&project.path).size(13.0).color(palette.text_secondary));
                                    if ui.button("移除").clicked() {
                                        action = Some(SettingsAction::RemoveProject(project.id.clone()));
                                    }
                                });
                            }

                            ui.add_space(12.0);
                            ui.separator();
                            ui.heading("通用自定义 Skills 目录");
                            ui.horizontal(|ui| {
                                ui.label("名称");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.settings_draft.new_custom_name)
                                        .desired_width(160.0),
                                );
                                ui.label("路径");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.settings_draft.new_custom_path)
                                        .desired_width(380.0),
                                );
                                if ui.button("选择").clicked() {
                                    action = Some(SettingsAction::BrowseCustomDir);
                                }
                                if ui.button("添加").clicked() {
                                    action = Some(SettingsAction::AddCustomDir);
                                }
                            });
                            ui.add_space(6.0);
                            for custom in &self.config.custom_sources {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&custom.name).strong());
                                    ui.label(RichText::new(&custom.path).size(13.0).color(palette.text_secondary));
                                    if ui.button("移除").clicked() {
                                        action = Some(SettingsAction::RemoveCustomDir(custom.id.clone()));
                                    }
                                });
                            }
                        }
                        SettingsTab::Appearance => {
                            ui.heading("显示与人体工学设置");
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label("界面主题");
                                if ui.selectable_label(self.config.dark_mode, "深色护眼主题").clicked()
                                    && !self.config.dark_mode
                                {
                                    self.toggle_theme();
                                }
                                if ui.selectable_label(!self.config.dark_mode, "浅色高对比主题").clicked()
                                    && self.config.dark_mode
                                {
                                    self.toggle_theme();
                                }
                            });
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label("界面整体缩放");
                                for scale in [0.9_f32, 1.0, 1.15, 1.3, 1.45] {
                                    let label = format!("{}%", (scale * 100.0).round() as i32);
                                    if ui
                                        .selectable_label((self.config.ui_scale - scale).abs() < 0.03, label)
                                        .clicked()
                                    {
                                        self.set_zoom(scale);
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            if ui
                                .checkbox(&mut self.config.hide_empty_sources, "左侧栏隐藏暂无内容的内置来源")
                                .changed()
                            {
                                let _ = self.config.save();
                            }
                        }
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("保存所有修改并关闭").strong().color(palette.ok))
                        .clicked()
                    {
                        action = Some(SettingsAction::SaveAll);
                    }
                    if ui.button("取消关闭").clicked() {
                        close_clicked = true;
                    }
                });
            });

        self.settings_open = open && !close_clicked;
        if let Some(action) = action {
            self.apply_settings_action(action);
        }
    }

    fn render_import(&mut self, ctx: &egui::Context) {
        if !self.import_open {
            return;
        }
        let destinations = match self.import_mode {
            Mode::Skills => destination_options(&self.config),
            Mode::Rules => rule_destination_options(&self.config),
        };
        let mut start = false;
        let title = if self.import_mode == Mode::Skills {
            "导入 Skill"
        } else {
            "导入 Rule"
        };
        egui::Window::new(title)
            .default_size([720.0, 280.0])
            .show(ctx, |ui| {
                ui.label(if self.import_mode == Mode::Skills {
                    "选择一个包含 SKILL.md 的文件夹。"
                } else {
                    "选择一个规则文件（如 .md / .mdc / .txt）。"
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.import_path).desired_width(540.0));
                    let pick_label = if self.import_mode == Mode::Skills {
                        "选择文件夹"
                    } else {
                        "选择文件"
                    };
                    if ui.button(pick_label).clicked() {
                        let picked = if self.import_mode == Mode::Skills {
                            rfd::FileDialog::new().pick_folder()
                        } else {
                            rfd::FileDialog::new().pick_file()
                        };
                        if let Some(path) = picked {
                            self.import_path = path.to_string_lossy().into_owned();
                        }
                    }
                });
                ui.checkbox(&mut self.import_move, "移动原路径（跨磁盘可能失败，建议使用复制）");
                ui.horizontal(|ui| {
                    ui.label("目标目录");
                    if destinations.is_empty() {
                        ui.label("没有可用目标目录，请先在设置中配置目录型的位置。");
                    } else {
                        self.import_dest = self.import_dest.min(destinations.len() - 1);
                        egui::ComboBox::from_id_salt("import_dest")
                            .selected_text(&destinations[self.import_dest].label)
                            .width(540.0)
                            .show_ui(ui, |ui| {
                                for (index, destination) in destinations.iter().enumerate() {
                                    ui.selectable_value(&mut self.import_dest, index, &destination.label);
                                }
                            });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        self.import_open = false;
                    }
                    if !destinations.is_empty() && ui.button("开始导入").clicked() {
                        start = true;
                    }
                });
            });

        if start {
            let source = expand_path(&self.import_path);
            let Some(destination) = destinations.get(self.import_dest).cloned() else {
                self.last_error = Some("请选择目标目录".into());
                self.import_open = false;
                return;
            };
            let move_item = self.import_move;
            match self.import_mode {
                Mode::Skills => {
                    if find_skill_file(&source).is_none() {
                        self.last_error = Some("所选文件夹中未找到 SKILL.md".into());
                        return;
                    }
                    self.import_open = false;
                    self.spawn_job("导入 Skill", move || {
                        let path = import_skill_folder(&source, &destination.path, move_item)?;
                        Ok(JobResult::Message(format!("已导入: {}", path.display()), true))
                    });
                }
                Mode::Rules => {
                    if !source.is_file() {
                        self.last_error = Some("请选择有效的规则文件".into());
                        return;
                    }
                    self.import_open = false;
                    self.spawn_job("导入 Rule", move || {
                        let path = import_rule_file(&source, &destination.path, move_item)?;
                        Ok(JobResult::Message(format!("已导入: {}", path.display()), true))
                    });
                }
            }
        }
    }

    fn render_new_rule(&mut self, ctx: &egui::Context) {
        if !self.new_rule_open {
            return;
        }
        let destinations = rule_destination_options(&self.config);
        let mut create = false;
        egui::Window::new("新建 Rule 文件")
            .default_size([720.0, 440.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("目标 Rules 目录");
                    if destinations.is_empty() {
                        ui.label("没有可用的目录型 Rules 位置，请先在设置中配置。");
                    } else {
                        self.new_rule_dest = self.new_rule_dest.min(destinations.len() - 1);
                        egui::ComboBox::from_id_salt("new_rule_dest")
                            .selected_text(&destinations[self.new_rule_dest].label)
                            .width(500.0)
                            .show_ui(ui, |ui| {
                                for (index, dest) in destinations.iter().enumerate() {
                                    ui.selectable_value(&mut self.new_rule_dest, index, &dest.label);
                                }
                            });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("文件名");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_rule_name)
                            .desired_width(320.0)
                            .hint_text("例如：coding-style.md"),
                    );
                });
                ui.label("规则内容");
                ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.new_rule_content)
                            .font(TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .desired_rows(12),
                    );
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        self.new_rule_open = false;
                    }
                    if !destinations.is_empty() && ui.button("创建规则").clicked() {
                        create = true;
                    }
                });
            });

        if create {
            let Some(destination) = destinations.get(self.new_rule_dest).cloned() else {
                return;
            };
            let name = self.new_rule_name.clone();
            let content = self.new_rule_content.clone();
            match create_rule_file(&destination.path, &name, &content) {
                Ok(path) => {
                    self.new_rule_open = false;
                    self.last_error = None;
                    self.status = format!("已创建规则: {}", path.display());
                    self.pending_scan = true;
                }
                Err(exc) => self.last_error = Some(exc.to_string()),
            }
        }
    }

    fn render_copy(&mut self, ctx: &egui::Context) {
        if !self.copy_open {
            return;
        }
        let Some(target) = self.modal_target.clone() else {
            self.copy_open = false;
            return;
        };
        let destinations = match &target {
            TargetItem::Skill(_) => destination_options(&self.config),
            TargetItem::Rule(_) => rule_destination_options(&self.config),
        };
        let mut start = false;
        egui::Window::new(format!("复制 {}", target.noun()))
            .default_size([700.0, 230.0])
            .show(ctx, |ui| {
                ui.label(format!("复制：{}", target.name()));
                ui.horizontal(|ui| {
                    ui.label("目标目录");
                    if destinations.is_empty() {
                        ui.label("没有可用的目标目录。");
                    } else {
                        self.copy_dest = self.copy_dest.min(destinations.len() - 1);
                        egui::ComboBox::from_id_salt("copy_dest")
                            .selected_text(&destinations[self.copy_dest].label)
                            .width(540.0)
                            .show_ui(ui, |ui| {
                                for (index, destination) in destinations.iter().enumerate() {
                                    ui.selectable_value(&mut self.copy_dest, index, &destination.label);
                                }
                            });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        self.copy_open = false;
                    }
                    if !destinations.is_empty() && ui.button("开始复制").clicked() {
                        start = true;
                    }
                });
            });

        if start {
            let Some(destination) = destinations.get(self.copy_dest).cloned() else { return };
            self.copy_open = false;
            match target {
                TargetItem::Skill(skill) => {
                    self.spawn_job("复制 Skill", move || {
                        let path = copy_skill(&skill, &destination.path)?;
                        Ok(JobResult::Message(format!("已复制到: {}", path.display()), true))
                    });
                }
                TargetItem::Rule(rule) => {
                    self.spawn_job("复制 Rule", move || {
                        let path = copy_rule(&rule, &destination.path)?;
                        Ok(JobResult::Message(format!("已复制到: {}", path.display()), true))
                    });
                }
            }
        }
    }

    fn render_rename(&mut self, ctx: &egui::Context) {
        if !self.rename_open {
            return;
        }
        let Some(target) = self.modal_target.clone() else {
            self.rename_open = false;
            return;
        };
        let mut start = false;
        egui::Window::new(format!("重命名 {}", target.noun()))
            .default_size([540.0, 180.0])
            .show(ctx, |ui| {
                ui.label("输入新的文件/文件夹名称：");
                ui.add(egui::TextEdit::singleline(&mut self.rename_value).desired_width(480.0));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        self.rename_open = false;
                    }
                    if ui.button("确定").clicked() {
                        start = true;
                    }
                });
            });

        if start {
            match validate_folder_name(&self.rename_value) {
                Ok(name) => {
                    self.rename_open = false;
                    match target {
                        TargetItem::Skill(skill) => {
                            self.spawn_job("重命名 Skill", move || {
                                rename_skill(&skill, &name)?;
                                Ok(JobResult::Message("重命名完成".into(), true))
                            });
                        }
                        TargetItem::Rule(rule) => {
                            self.spawn_job("重命名 Rule", move || {
                                rename_rule(&rule, &name)?;
                                Ok(JobResult::Message("重命名完成".into(), true))
                            });
                        }
                    }
                }
                Err(exc) => self.last_error = Some(exc.to_string()),
            }
        }
    }

    fn render_delete(&mut self, ctx: &egui::Context, palette: Palette) {
        if !self.delete_open {
            return;
        }
        let Some(target) = self.modal_target.clone() else {
            self.delete_open = false;
            return;
        };
        let mut start = false;
        egui::Window::new("确认删除")
            .default_size([540.0, 190.0])
            .show(ctx, |ui| {
                ui.label(format!("确定将「{}」移入回收站吗？", target.name()));
                ui.label(
                    RichText::new("文件会被移入系统回收站，可在需要时恢复。")
                        .size(13.5)
                        .color(palette.text_secondary),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        self.delete_open = false;
                    }
                    if ui
                        .button(RichText::new("移入回收站").color(palette.danger).strong())
                        .clicked()
                    {
                        start = true;
                    }
                });
            });

        if start {
            self.delete_open = false;
            match target {
                TargetItem::Skill(skill) => {
                    self.spawn_job("删除 Skill", move || {
                        delete_skill(&skill)?;
                        Ok(JobResult::Message("已移入回收站".into(), true))
                    });
                }
                TargetItem::Rule(rule) => {
                    self.spawn_job("删除 Rule", move || {
                        delete_rule(&rule)?;
                        Ok(JobResult::Message("已移入回收站".into(), true))
                    });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_item_card(
    ui: &mut Ui,
    palette: Palette,
    id: &str,
    title: &str,
    subtitle: &str,
    description: &str,
    status_label: &str,
    disabled: bool,
    error: &str,
    duplicate: bool,
    size_bytes: u64,
    modified_at: DateTime<Local>,
    selected: bool,
    item: &TargetItem,
    action: &mut Option<Action>,
) -> bool {
    let mut clicked = false;
    let status_color = if !error.is_empty() {
        palette.danger
    } else if disabled {
        palette.warn
    } else {
        palette.ok
    };

    ui.push_id(id, |ui| {
        let hover_mem_id = ui.make_persistent_id(("card_hover", id));
        let was_hovered = ui
            .ctx()
            .memory(|mem| mem.data.get_temp::<bool>(hover_mem_id).unwrap_or(false));
        let scope_resp = ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt(("card", id))
                .sense(Sense::click()),
            |ui| {
                let fill = if selected {
                    palette.card_selected
                } else if was_hovered {
                    palette.card_hover
                } else {
                    palette.card_bg
                };
                let stroke = if selected {
                    Stroke::new(1.5_f32, palette.accent)
                } else {
                    Stroke::new(1.0_f32, palette.card_border)
                };

                egui::Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_max_width(ui.available_width());
                        ui.style_mut().interaction.selectable_labels = false;
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

                        // 固定分配左右两段宽度，避免 right_to_left 内嵌 left_to_right 每帧撑大宽度
                        ui.horizontal(|ui| {
                            let total = ui.available_width();
                            let spacing = ui.spacing().item_spacing.x;
                            let right_w = 236.0_f32.min((total * 0.6).max(120.0));
                            let left_w = (total - right_w - spacing).max(40.0);
                            let row_h = ui.spacing().interact_size.y;

                            ui.allocate_ui_with_layout(
                                egui::vec2(left_w, row_h),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    if duplicate {
                                        pill_badge(ui, "同名", palette.warn);
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title)
                                                .size(16.0)
                                                .strong()
                                                .color(palette.text_primary),
                                        )
                                        .truncate(),
                                    );
                                },
                            );

                            ui.allocate_ui_with_layout(
                                egui::vec2(right_w, row_h),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.menu_button(RichText::new("⋯").size(15.0), |ui| {
                                        render_item_menu(ui, item, palette, action);
                                    });
                                    ui.label(
                                        RichText::new(modified_at.format("%m-%d %H:%M").to_string())
                                            .size(12.5)
                                            .color(palette.text_secondary),
                                    );
                                    ui.label(
                                        RichText::new(format_size(size_bytes))
                                            .size(12.5)
                                            .color(palette.text_secondary),
                                    );
                                    pill_badge(ui, status_label, status_color);
                                },
                            );
                        });

                        ui.label(
                            RichText::new(subtitle)
                                .size(13.0)
                                .color(palette.text_secondary),
                        );
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(description)
                                    .size(13.5)
                                    .color(palette.text_primary),
                            )
                            .wrap(),
                        );
                        if !error.is_empty() {
                            ui.label(RichText::new(error).size(13.0).color(palette.danger));
                        }
                    });
            },
        );

        let resp = scope_resp.response;
        let is_hovered = resp.hovered();
        if is_hovered != was_hovered {
            ui.ctx().memory_mut(|mem| mem.data.insert_temp(hover_mem_id, is_hovered));
            ui.ctx().request_repaint();
        }
        if resp.clicked() || resp.secondary_clicked() {
            clicked = true;
        }
        if resp.double_clicked() {
            *action = Some(Action::OpenFolder(item.clone()));
        }
        resp.context_menu(|ui| {
            render_item_menu(ui, item, palette, action);
        });
        ui.add_space(6.0);
    });

    clicked
}

fn render_item_menu(
    ui: &mut Ui,
    item: &TargetItem,
    palette: Palette,
    action: &mut Option<Action>,
) {
    ui.set_min_width(170.0);
    let toggle_label = if item.disabled() {
        format!("启用 {}", item.noun())
    } else {
        format!("停用 {}", item.noun())
    };
    if ui.button(toggle_label).clicked() {
        *action = Some(Action::ToggleItem(item.clone()));
        ui.close_menu();
    }
    if ui.button("打开所在文件夹").clicked() {
        *action = Some(Action::OpenFolder(item.clone()));
        ui.close_menu();
    }
    let open_file_label = match item {
        TargetItem::Skill(_) => "外部编辑 SKILL.md",
        TargetItem::Rule(_) => "用默认编辑器打开",
    };
    if ui.button(open_file_label).clicked() {
        *action = Some(Action::OpenExternalFile(item.clone()));
        ui.close_menu();
    }
    if ui.button("复制路径").clicked() {
        *action = Some(Action::CopyPath(item.path().clone()));
        ui.close_menu();
    }
    ui.separator();
    if ui.button("复制到其他位置…").clicked() {
        *action = Some(Action::CopyItem(item.clone()));
        ui.close_menu();
    }
    if ui.button("导出为 ZIP…").clicked() {
        *action = Some(Action::ExportItem(item.clone()));
        ui.close_menu();
    }
    if ui.button("备份到备份目录").clicked() {
        *action = Some(Action::BackupItem(item.clone()));
        ui.close_menu();
    }
    ui.separator();
    if ui.button("重命名…").clicked() {
        *action = Some(Action::RenameItem(item.clone()));
        ui.close_menu();
    }
    if ui
        .button(RichText::new("移入回收站").color(palette.danger))
        .clicked()
    {
        *action = Some(Action::DeleteItem(item.clone()));
        ui.close_menu();
    }
}

fn render_stat_card(ui: &mut Ui, palette: Palette, title: &str, value: &str, note: &str) {
    egui::Frame::new()
        .fill(palette.card_bg)
        .stroke(Stroke::new(1.0_f32, palette.card_border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(title).size(12.5).color(palette.text_secondary));
            ui.label(RichText::new(value).size(21.0).strong().color(palette.text_primary));
            ui.label(RichText::new(note).size(12.0).color(palette.text_secondary));
        });
}

fn render_stats_row(ui: &mut Ui, palette: Palette, cards: [(&str, String, &str); 4]) {
    if ui.available_width() >= 440.0 {
        ui.columns(4, |cols| {
            for (idx, (title, value, note)) in cards.iter().enumerate() {
                render_stat_card(&mut cols[idx], palette, title, value, note);
            }
        });
    } else {
        ui.columns(2, |cols| {
            render_stat_card(&mut cols[0], palette, cards[0].0, &cards[0].1, cards[0].2);
            render_stat_card(&mut cols[1], palette, cards[1].0, &cards[1].1, cards[1].2);
        });
        ui.add_space(6.0);
        ui.columns(2, |cols| {
            render_stat_card(&mut cols[0], palette, cards[2].0, &cards[2].1, cards[2].2);
            render_stat_card(&mut cols[1], palette, cards[3].0, &cards[3].1, cards[3].2);
        });
    }
}

fn empty_state(ui: &mut Ui, palette: Palette, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(70.0);
        ui.label(RichText::new(title).size(18.0).strong().color(palette.text_primary));
        ui.add_space(6.0);
        ui.label(RichText::new(hint).size(14.0).color(palette.text_secondary));
    });
}

fn mode_tab_button(
    ui: &mut Ui,
    label: String,
    active: bool,
    palette: Palette,
) -> egui::Response {
    let text = if active {
        RichText::new(label).size(15.0).strong().color(palette.text_primary)
    } else {
        RichText::new(label).size(15.0).color(palette.text_secondary)
    };
    let fill = if active {
        palette.card_selected
    } else {
        palette.card_bg
    };
    let stroke = if active {
        Stroke::new(1.5_f32, palette.accent)
    } else {
        Stroke::new(1.0_f32, palette.card_border)
    };
    ui.add(egui::Button::new(text).fill(fill).stroke(stroke).corner_radius(6.0))
}

fn pill_badge(ui: &mut Ui, text: &str, color: Color32) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    let stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110));
    ui.vertical(|ui| {
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(5.0)
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(text).size(12.5).color(color));
            });
    });
}

/// 轻量级 Markdown 排版渲染器（支持标题、列表、代码块、引用、分隔线与正文）。
fn render_markdown(ui: &mut Ui, markdown: &str, palette: Palette) {
    let mut in_code = false;
    let mut code_buf = String::new();
    let mut lines_rendered = 0usize;

    for line in markdown.lines() {
        lines_rendered += 1;
        if lines_rendered > 1200 {
            ui.label(
                RichText::new("…文档较长，已截断预览；可切换到「源码编辑」查看全部内容。")
                    .size(13.5)
                    .color(palette.warn),
            );
            break;
        }

        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                render_code_block(ui, &code_buf, palette);
                code_buf.clear();
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(line);
            continue;
        }

        if trimmed.is_empty() {
            ui.add_space(4.0);
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            ui.separator();
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("#### ") {
            ui.add_space(4.0);
            wrap_anywhere_label(ui, rest, 15.5, FontFamily::Proportional, palette.text_primary);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            ui.add_space(6.0);
            wrap_anywhere_label(ui, rest, 17.0, FontFamily::Proportional, palette.text_primary);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            ui.add_space(8.0);
            wrap_anywhere_label(ui, rest, 18.5, FontFamily::Proportional, palette.accent);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            ui.add_space(10.0);
            wrap_anywhere_label(ui, rest, 21.0, FontFamily::Proportional, palette.text_primary);
            ui.separator();
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("> ") {
            egui::Frame::new()
                .fill(palette.card_bg)
                .stroke(Stroke::new(1.0_f32, palette.accent))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    wrap_anywhere_label(
                        ui,
                        &clean_inline_md(rest),
                        14.5,
                        FontFamily::Proportional,
                        palette.text_secondary,
                    );
                });
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            let indent = (line.len() - trimmed.len()).min(12) as f32 * 6.0;
            ui.horizontal_top(|ui| {
                ui.add_space(6.0 + indent);
                ui.label(RichText::new("•").size(15.0).color(palette.accent));
                wrap_anywhere_label(
                    ui,
                    &clean_inline_md(rest),
                    15.0,
                    FontFamily::Proportional,
                    palette.text_primary,
                );
            });
            continue;
        }

        wrap_anywhere_label(
            ui,
            &clean_inline_md(line),
            15.0,
            FontFamily::Proportional,
            palette.text_primary,
        );
    }

    if in_code && !code_buf.is_empty() {
        render_code_block(ui, &code_buf, palette);
    }
}

fn render_code_block(ui: &mut Ui, code: &str, palette: Palette) {
    egui::Frame::new()
        .fill(palette.code_bg)
        .stroke(Stroke::new(1.0_f32, palette.card_border))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_max_width(ui.available_width());
            wrap_anywhere_label(ui, code, 14.0, FontFamily::Monospace, palette.text_primary);
        });
    ui.add_space(4.0);
}

fn wrap_anywhere_label(ui: &mut Ui, text: &str, size: f32, family: FontFamily, color: Color32) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: FontId::new(size, family),
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = ui.available_width().max(24.0);
    job.wrap.break_anywhere = true;
    ui.add(egui::Label::new(job));
}

fn clean_inline_md(text: &str) -> String {
    text.replace("**", "").replace("__", "")
}

fn append_or_set_path(target: &mut String, path: &str) {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        *target = path.to_string();
    } else if !split_paths(trimmed).iter().any(|p| p.eq_ignore_ascii_case(path)) {
        target.push(';');
        target.push_str(path);
    }
}

fn strip_disabled_suffix(name: &str) -> &str {
    let lower = name.to_lowercase();
    if lower.ends_with(".disabled") {
        &name[..name.len() - ".disabled".len()]
    } else {
        name
    }
}

fn configure_style(ctx: &egui::Context, config: &Config) {
    let palette = Palette::from_dark(config.dark_mode);
    let mut visuals = if config.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = palette.panel_bg;
    visuals.window_fill = palette.card_bg;
    visuals.extreme_bg_color = palette.code_bg;
    visuals.faint_bg_color = palette.card_hover;
    visuals.selection.bg_fill = palette.card_selected;
    visuals.selection.stroke = Stroke::new(1.2_f32, palette.accent);
    visuals.override_text_color = Some(palette.text_primary);
    visuals.widgets.noninteractive.bg_fill = palette.card_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_secondary);
    visuals.widgets.inactive.bg_fill = palette.card_hover;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    visuals.widgets.hovered.bg_fill = palette.card_selected;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, palette.text_primary);
    visuals.widgets.active.bg_fill = palette.accent;
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(15.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(14.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(14.5, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        );
        style.spacing.item_spacing = egui::vec2(9.0, 7.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.scroll.bar_width = 10.0;
        style.spacing.scroll.handle_min_length = 28.0;
    });

    ctx.set_zoom_factor(config.ui_scale);
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max_chars).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_app(ctx: &egui::Context) -> SkillManagerApp {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "noto_cjk".into(),
            std::sync::Arc::new(egui::FontData::from_owned(
                include_bytes!("../assets/NotoSansCJKsc-Regular.otf").to_vec(),
            )),
        );
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .push("noto_cjk".into());
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .push("noto_cjk".into());
        ctx.set_fonts(fonts);
        let config = Config::default();
        configure_style(ctx, &config);
        let sources = all_sources(&config);
        let mut metadata = std::collections::BTreeMap::new();
        metadata.insert("name".into(), "a-stock-technical-analysis".into());
        metadata.insert(
            "description".into(),
            "Manage HUST email https://very-long-unbroken-domain.example.com/some/very/long/endpoint/path/without/spaces/at/all and Chinese text".into(),
        );
        let skill = Skill {
            id: "s1".into(),
            name: "a-stock-technical-analysis".into(),
            folder_name: "eastmoney-stock-analysis".into(),
            path: PathBuf::from(r"C:\Users\jin\.codex\skills\eastmoney-stock-analysis\very_long_folder_name"),
            root: PathBuf::from(r"C:\Users\jin\.codex\skills"),
            source_id: "agent:codex".into(),
            source_name: "OpenAI Codex".into(),
            agent_name: "OpenAI Codex".into(),
            scope: "用户级",
            description: "https://very-long-unbroken-url.example.com/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p".into(),
            metadata,
            raw_text: "---\nname: demo\n---\n# Title\n\n```bash\nvery_long_unbroken_command_line_token_1234567890_abcdefghijklmnopqrstuvwxyz_0123456789\n```\n".into(),
            body_text: "# Title\n\n- bullet with https://very-long-unbroken-url.example.com/1234567890/abcdefghijklmnopqrstuvwxyz\n\n```bash\nvery_long_unbroken_command_line_token_1234567890_abcdefghijklmnopqrstuvwxyz_0123456789\n```\n".into(),
            disabled: false,
            file_count: 4,
            size_bytes: 10854,
            modified_at: Local::now(),
            relative_path: "eastmoney-stock-analysis".into(),
            is_symlink: false,
            error: String::new(),
        };
        let settings_draft = SettingsDraft::from_config(&config);
        SkillManagerApp {
            ctx: ctx.clone(),
            config,
            sources,
            skills: vec![skill.clone()],
            rules: Vec::new(),
            mode: Mode::Skills,
            selected_skill: Some(skill),
            selected_rule: None,
            selected_files: vec![FileEntry {
                relative: "scripts/very_long_unbroken_script_filename_without_spaces_1234567890.py".into(),
                is_dir: false,
                size: 4096,
            }],
            editor_text: "very_long_unbroken_line_1234567890_abcdefghijklmnopqrstuvwxyz_0123456789_more_chars".into(),
            editor_dirty: true,
            preview_edit_mode: false,
            source_filter: "all".into(),
            search: String::new(),
            focus_search: false,
            filter: Filter::All,
            sort: Sort::Name,
            skill_counts: HashMap::new(),
            rule_counts: HashMap::new(),
            duplicate_skill_names: HashSet::new(),
            duplicate_rule_names: HashSet::new(),
            status: "就绪".into(),
            last_error: None,
            job: None,
            pending_scan: false,
            settings_open: false,
            settings_tab: SettingsTab::CustomAgents,
            settings_draft,
            import_open: false,
            import_mode: Mode::Skills,
            import_path: String::new(),
            import_dest: 0,
            import_move: false,
            new_rule_open: false,
            new_rule_name: String::new(),
            new_rule_dest: 0,
            new_rule_content: String::new(),
            modal_target: None,
            copy_open: false,
            copy_dest: 0,
            rename_open: false,
            rename_value: String::new(),
            delete_open: false,
        }
    }

    #[test]
    fn right_panel_shrinks_and_stays_narrow_without_bouncing_back() {
        let ctx = egui::Context::default();
        let mut app = dummy_app(&ctx);

        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0))),
            ..Default::default()
        };

        // 1. 初始帧
        for _ in 0..3 {
            let _ = ctx.run(screen.clone(), |ctx| app.render_ui(ctx));
        }

        // 2. 模拟把右侧栏左边边界往右拖到 x = 1120（宽度 = 320px）
        let detail_id = egui::Id::new("detail");
        let before = egui::containers::panel::PanelState::load(&ctx, detail_id).unwrap();
        let resize_x = before.rect.min.x;
        let drag_y = 450.0;

        let mut press = screen.clone();
        press.events.push(egui::Event::PointerMoved(egui::pos2(resize_x, drag_y)));
        press.events.push(egui::Event::PointerButton {
            pos: egui::pos2(resize_x, drag_y),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(press, |ctx| app.render_ui(ctx));

        let mut drag = screen.clone();
        drag.events.push(egui::Event::PointerMoved(egui::pos2(1120.0, drag_y)));
        let _ = ctx.run(drag, |ctx| app.render_ui(ctx));

        let mut release = screen.clone();
        release.events.push(egui::Event::PointerMoved(egui::pos2(1120.0, drag_y)));
        release.events.push(egui::Event::PointerButton {
            pos: egui::pos2(1120.0, drag_y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(release, |ctx| app.render_ui(ctx));

        // 3. 松开后在排版预览与源码编辑两种模式下各跑几帧，均不应弹回
        for _ in 0..3 {
            let _ = ctx.run(screen.clone(), |ctx| app.render_ui(ctx));
        }
        app.preview_edit_mode = true;
        for _ in 0..3 {
            let _ = ctx.run(screen.clone(), |ctx| app.render_ui(ctx));
        }

        let after = egui::containers::panel::PanelState::load(&ctx, detail_id).unwrap();
        assert!(
            after.rect.width() <= 330.0,
            "right panel bounced back! before={}, after={}",
            before.rect.width(),
            after.rect.width()
        );
    }
}

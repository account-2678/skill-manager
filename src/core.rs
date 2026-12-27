use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use walkdir::WalkDir;

use crate::agents::{AgentProfile, BUILTIN_AGENTS};
use crate::rules::{scan_rule_location, Rule};

pub const SKILL_FILE: &str = "SKILL.md";
pub const DISABLED_SUFFIX: &str = ".disabled";
pub const MAX_SCAN_DEPTH: usize = 10;
pub const MAX_SCAN_DIRS: usize = 50_000;
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

pub(crate) const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Global,
    Agent,
    Project,
    Custom,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Global => "用户级",
            SourceKind::Agent => "自定义 Agent",
            SourceKind::Project => "项目级",
            SourceKind::Custom => "自定义目录",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomEntry {
    pub id: String,
    pub name: String,
    pub path: String,
}

/// 用户自定义的 Agent：可以分别指定用户级 / 项目级的 Skills 与 Rules 位置。
/// 每个字段都支持用 `;` 分隔多个路径；Rules 路径既可以是文件也可以是目录。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomAgentEntry {
    pub id: String,
    pub name: String,
    pub skills_path: String,
    pub rules_path: String,
    pub project_skills: String,
    pub project_rules: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub projects: Vec<ProjectEntry>,
    pub custom_sources: Vec<CustomEntry>,
    pub custom_agents: Vec<CustomAgentEntry>,
    pub path_overrides: BTreeMap<String, String>,
    pub rules_overrides: BTreeMap<String, String>,
    pub last_source: String,
    pub last_filter: String,
    pub last_sort: String,
    pub last_mode: String,
    pub ui_scale: f32,
    pub dark_mode: bool,
    pub hide_empty_sources: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 3,
            projects: Vec::new(),
            custom_sources: Vec::new(),
            custom_agents: Vec::new(),
            path_overrides: BTreeMap::new(),
            rules_overrides: BTreeMap::new(),
            last_source: "all".into(),
            last_filter: "all".into(),
            last_sort: "name".into(),
            last_mode: "skills".into(),
            ui_scale: 1.0,
            dark_mode: true,
            hide_empty_sources: true,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let mut config: Config = match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        if !(0.6..=2.5).contains(&config.ui_scale) {
            config.ui_scale = 1.0;
        }
        config.version = 3;
        config
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, path)?;
        Ok(())
    }

    /// 添加项目目录（不立即保存，由调用者统一保存）。返回 false 表示已存在。
    pub fn add_project(&mut self, path: &str) -> bool {
        let expanded = expand_path(path);
        let key = path_key(&expanded);
        if self.projects.iter().any(|item| path_key(&expand_path(&item.path)) == key) {
            return false;
        }
        let name = expanded
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("项目")
            .to_string();
        self.projects.push(ProjectEntry {
            id: stable_id("project", &key),
            name,
            path: expanded.to_string_lossy().into_owned(),
        });
        true
    }

    pub fn add_custom(&mut self, name: &str, path: &str) -> Result<()> {
        if path.trim().is_empty() {
            bail!("请先选择或输入自定义目录");
        }
        let expanded = expand_path(path);
        let key = path_key(&expanded);
        let id = stable_id("custom", &key);
        let display_name = if name.trim().is_empty() {
            expanded
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("自定义目录")
                .to_string()
        } else {
            name.trim().to_string()
        };
        let item = CustomEntry {
            id: id.clone(),
            name: display_name,
            path: expanded.to_string_lossy().into_owned(),
        };
        if let Some(existing) = self.custom_sources.iter_mut().find(|entry| entry.id == id) {
            *existing = item;
        } else {
            self.custom_sources.push(item);
        }
        Ok(())
    }

    pub fn add_custom_agent(&mut self, entry: &CustomAgentEntry) -> Result<()> {
        let name = entry.name.trim();
        if name.is_empty() {
            bail!("请填写 Agent 名称");
        }
        if [&entry.skills_path, &entry.rules_path, &entry.project_skills, &entry.project_rules]
            .iter()
            .all(|value| value.trim().is_empty())
        {
            bail!("请至少填写一个 Skills 或 Rules 位置");
        }
        let mut item = entry.clone();
        item.name = name.to_string();
        let mut seed = format!("{}|{}", name.to_lowercase(), Local::now().timestamp_nanos_opt().unwrap_or_default());
        while self.custom_agents.iter().any(|agent| agent.id == stable_id("cagent", &seed)) {
            seed.push('+');
        }
        item.id = stable_id("cagent", &seed);
        self.custom_agents.push(item);
        Ok(())
    }
}

/// 项目级扫描规则：在项目目录下查找某个 Agent 的相对 Skills / Rules 路径。
#[derive(Clone, Debug)]
pub struct ProjectSpec {
    pub agent: String,
    pub skills: String,
    pub rules: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Source {
    pub id: String,
    pub name: String,
    /// Skills 目录，可用 `;` 分隔多个；项目来源则为项目根目录
    pub path: String,
    /// Rules 文件或目录，可用 `;` 分隔多个
    pub rules_path: String,
    pub kind: SourceKind,
    pub enabled: bool,
    pub builtin: bool,
    pub agent_id: String,
    pub note: String,
    pub project_specs: Vec<ProjectSpec>,
}

impl Source {
    pub fn scope_label(&self) -> &'static str {
        self.kind.label()
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub folder_name: String,
    pub path: PathBuf,
    pub root: PathBuf,
    pub source_id: String,
    pub source_name: String,
    pub agent_name: String,
    pub scope: &'static str,
    pub description: String,
    pub metadata: BTreeMap<String, String>,
    pub raw_text: String,
    pub body_text: String,
    pub disabled: bool,
    pub file_count: usize,
    pub size_bytes: u64,
    pub modified_at: DateTime<Local>,
    pub relative_path: String,
    pub is_symlink: bool,
    pub error: String,
}

impl Skill {
    pub fn name_key(&self) -> String {
        self.name.trim().to_lowercase()
    }

    pub fn status_label(&self) -> &'static str {
        if !self.error.is_empty() {
            "异常"
        } else if self.disabled {
            "已停用"
        } else {
            "已启用"
        }
    }

    pub fn skill_file(&self) -> Option<PathBuf> {
        find_skill_file(&self.path)
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ScanOutcome {
    pub source: Source,
    pub skills: Vec<Skill>,
    pub rules: Vec<Rule>,
    pub message: String,
    pub error: String,
}

#[derive(Clone, Debug, Default)]
pub struct ScanResult {
    pub outcomes: Vec<ScanOutcome>,
}

impl ScanResult {
    pub fn skills(&self) -> Vec<Skill> {
        self.outcomes.iter().flat_map(|item| item.skills.clone()).collect()
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.outcomes.iter().flat_map(|item| item.rules.clone()).collect()
    }

    pub fn errors(&self) -> Vec<String> {
        self.outcomes
            .iter()
            .filter(|item| !item.error.is_empty())
            .map(|item| format!("{}: {}", item.source.name, item.error))
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Destination {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub relative: String,
    pub is_dir: bool,
    pub size: u64,
}

pub fn config_path() -> PathBuf {
    if let Some(value) = std::env::var_os("SKILLMANAGER_CONFIG_DIR") {
        return PathBuf::from(value).join("config.json");
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(value) = std::env::var_os("APPDATA") {
            return PathBuf::from(value).join("SkillManagerRust").join("config.json");
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
        .join("SkillManagerRust")
        .join("config.json")
}

pub fn expand_path(value: &str) -> PathBuf {
    let mut value = value.trim().trim_matches('"').to_string();
    if value == "~" || value.starts_with("~/") || value.starts_with("~\\") {
        if let Some(home) = dirs::home_dir() {
            value = format!("{}{}", home.to_string_lossy(), &value[1..]);
        }
    }
    for _ in 0..8 {
        let mut changed = false;
        let mut output = String::with_capacity(value.len());
        let mut chars = value.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '%' {
                let mut name = String::new();
                while let Some(&next) = chars.peek() {
                    if next == '%' {
                        chars.next();
                        break;
                    }
                    name.push(next);
                    chars.next();
                }
                if let Ok(replacement) = std::env::var(&name) {
                    output.push_str(&replacement);
                    changed = true;
                } else {
                    output.push('%');
                    output.push_str(&name);
                    output.push('%');
                }
            } else {
                output.push(ch);
            }
        }
        value = output;
        if !changed {
            break;
        }
    }
    PathBuf::from(value)
}

/// 把 `a;b;c`（或换行分隔）拆分为多个路径。
pub fn split_paths(value: &str) -> Vec<String> {
    value
        .split([';', '\n'])
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn stable_id(prefix: &str, value: &str) -> String {
    let mut hash: u64 = 1469598103934665603;
    for byte in value.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{prefix}{hash:016x}")
}

/// 内置 Agent 的默认 Skills 路径（考虑环境变量）。
pub fn builtin_default_skills(agent: &AgentProfile) -> String {
    let env_dir = match agent.id {
        "minimax" => std::env::var("MINIMAX_DATA_DIR").ok().or_else(|| std::env::var("MAVIS_DATA_DIR").ok()),
        "workbuddy" => std::env::var("WORKBUDDY_CONFIG_DIR").ok(),
        "workbuddy_ai" => std::env::var("WORKBUDDY_AI_CONFIG_DIR").ok(),
        _ => None,
    };
    match env_dir {
        Some(value) => PathBuf::from(value).join("skills").to_string_lossy().into_owned(),
        None => agent.global_path.to_string(),
    }
}

fn builtin_source(agent: &AgentProfile, config: &Config) -> Source {
    let path = config
        .path_overrides
        .get(agent.id)
        .cloned()
        .unwrap_or_else(|| builtin_default_skills(agent));
    let rules_path = config
        .rules_overrides
        .get(agent.id)
        .cloned()
        .unwrap_or_else(|| agent.global_rules.to_string());
    Source {
        id: format!("agent:{}", agent.id),
        name: agent.name.to_string(),
        path,
        rules_path,
        kind: SourceKind::Global,
        enabled: true,
        builtin: true,
        agent_id: agent.id.to_string(),
        note: agent.note.to_string(),
        project_specs: Vec::new(),
    }
}

fn custom_agent_source(item: &CustomAgentEntry) -> Source {
    Source {
        id: item.id.clone(),
        name: item.name.clone(),
        path: item.skills_path.clone(),
        rules_path: item.rules_path.clone(),
        kind: SourceKind::Agent,
        enabled: true,
        builtin: false,
        agent_id: item.id.clone(),
        note: item.note.clone(),
        project_specs: Vec::new(),
    }
}

pub fn project_specs(config: &Config) -> Vec<ProjectSpec> {
    let mut specs: Vec<ProjectSpec> = BUILTIN_AGENTS
        .iter()
        .map(|agent| ProjectSpec {
            agent: agent.name.to_string(),
            skills: agent.project_path.to_string(),
            rules: agent.project_rules.to_string(),
        })
        .collect();
    specs.extend(config.custom_agents.iter().map(|agent| ProjectSpec {
        agent: agent.name.clone(),
        skills: agent.project_skills.clone(),
        rules: agent.project_rules.clone(),
    }));
    specs
}

pub fn all_sources(config: &Config) -> Vec<Source> {
    let mut sources: Vec<Source> = BUILTIN_AGENTS
        .iter()
        .map(|agent| builtin_source(agent, config))
        .collect();
    sources.extend(config.custom_agents.iter().map(custom_agent_source));
    let specs = project_specs(config);
    sources.extend(config.projects.iter().map(|item| Source {
        id: item.id.clone(),
        name: item.name.clone(),
        path: item.path.clone(),
        rules_path: String::new(),
        kind: SourceKind::Project,
        enabled: true,
        builtin: false,
        agent_id: String::new(),
        note: String::new(),
        project_specs: specs.clone(),
    }));
    sources.extend(config.custom_sources.iter().map(|item| Source {
        id: item.id.clone(),
        name: item.name.clone(),
        path: item.path.clone(),
        rules_path: String::new(),
        kind: SourceKind::Custom,
        enabled: true,
        builtin: false,
        agent_id: String::new(),
        note: String::new(),
        project_specs: Vec::new(),
    }));
    sources
}

fn disabled_variant(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!("{name}{DISABLED_SUFFIX}")))
}

fn push_merged(list: &mut Vec<(PathBuf, Vec<String>)>, path: PathBuf, agent: &str) {
    let key = path_key(&path);
    if let Some((_, agents)) = list.iter_mut().find(|(existing, _)| path_key(existing) == key) {
        if !agents.iter().any(|item| item == agent) {
            agents.push(agent.to_string());
        }
    } else {
        list.push((path, vec![agent.to_string()]));
    }
}

fn join_agents(list: Vec<(PathBuf, Vec<String>)>) -> Vec<(PathBuf, String)> {
    list.into_iter()
        .map(|(path, agents)| {
            let label = if agents.len() > 3 {
                format!("{} 等 {} 个", agents[..3].join(" / "), agents.len())
            } else {
                agents.join(" / ")
            };
            (path, label)
        })
        .collect()
}

/// 解析一个来源对应的 Skills 根目录与 Rules 位置（路径, Agent 显示名）。
pub fn source_locations(source: &Source) -> (Vec<(PathBuf, String)>, Vec<(PathBuf, String)>) {
    if source.kind == SourceKind::Project {
        let project = expand_path(&source.path);
        let mut skills = Vec::new();
        let mut rules = Vec::new();
        for spec in &source.project_specs {
            for relative in split_paths(&spec.skills) {
                let candidate = project.join(&relative);
                if candidate.is_dir() {
                    push_merged(&mut skills, candidate, &spec.agent);
                }
            }
            for relative in split_paths(&spec.rules) {
                let candidate = project.join(&relative);
                let exists = candidate.exists()
                    || disabled_variant(&candidate).map(|path| path.is_file()).unwrap_or(false);
                if exists {
                    push_merged(&mut rules, candidate, &spec.agent);
                }
            }
        }
        (join_agents(skills), join_agents(rules))
    } else {
        let skills = split_paths(&source.path)
            .iter()
            .map(|path| (expand_path(path), source.name.clone()))
            .collect();
        let rules = split_paths(&source.rules_path)
            .iter()
            .map(|path| (expand_path(path), source.name.clone()))
            .collect();
        (skills, rules)
    }
}

fn looks_like_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("");
    path.extension().is_some() || (name.starts_with('.') && name.len() > 1 && name.ends_with("rules"))
}

pub fn destination_options(config: &Config) -> Vec<Destination> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for source in all_sources(config) {
        let (skills, _) = source_locations(&source);
        for (path, agent) in skills {
            if seen.insert(path_key(&path)) {
                let label = if source.kind == SourceKind::Project {
                    format!("{} · {} · 项目级", source.name, agent)
                } else {
                    format!("{} · {}", source.name, source.scope_label())
                };
                result.push(Destination { label, path });
            }
        }
    }
    result
}

/// 可作为 Rule 复制目标的目录（只列出目录型的 Rules 位置）。
pub fn rule_destination_options(config: &Config) -> Vec<Destination> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for source in all_sources(config) {
        let (_, rules) = source_locations(&source);
        for (path, agent) in rules {
            let is_dir = path.is_dir() || (!path.exists() && !looks_like_file(&path));
            if !is_dir || !seen.insert(path_key(&path)) {
                continue;
            }
            let label = if source.kind == SourceKind::Project {
                format!("{} · {} · 项目级", source.name, agent)
            } else {
                format!("{} · {}", source.name, source.scope_label())
            };
            result.push(Destination { label, path });
        }
    }
    result
}

pub(crate) fn is_ignored(name: &str) -> bool {
    IGNORED_DIRS.iter().any(|item| item.eq_ignore_ascii_case(name))
}

pub fn find_skill_file(folder: &Path) -> Option<PathBuf> {
    let direct = folder.join(SKILL_FILE);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(folder).ok()?;
    for entry in entries.flatten() {
        if entry.file_type().ok()?.is_file()
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(SKILL_FILE)
        {
            return Some(entry.path());
        }
    }
    None
}

fn clean_scalar(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        if bytes[0] == bytes[bytes.len() - 1] && (bytes[0] == b'\'' || bytes[0] == b'"') {
            return value[1..value.len() - 1].to_string();
        }
    }
    if value.starts_with('[') && value.ends_with(']') {
        return value[1..value.len() - 1]
            .split(',')
            .map(|part| part.trim().trim_matches(['\'', '"']))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
    }
    if value.eq_ignore_ascii_case("null")
        || value.eq_ignore_ascii_case("none")
        || value.eq_ignore_ascii_case("~")
    {
        return String::new();
    }
    value.to_string()
}

pub fn parse_frontmatter(text: &str) -> (BTreeMap<String, String>, String) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|line| line.trim()) != Some("---") {
        return (BTreeMap::new(), text.to_string());
    }
    let end = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| matches!(line.trim(), "---" | "..."))
        .map(|(index, _)| index);
    let Some(end) = end else {
        return (BTreeMap::new(), text.to_string());
    };
    let mut metadata = BTreeMap::new();
    let mut index = 1;
    while index < end {
        let line = lines[index];
        if line.trim().is_empty() || line.starts_with(char::is_whitespace) || !line.contains(':') {
            index += 1;
            continue;
        }
        let (key, value) = line.split_once(':').unwrap();
        let key = key.trim();
        let value = value.trim();
        if matches!(value, ">" | ">-" | "|" | "|-") {
            let mut block = Vec::new();
            index += 1;
            while index < end && (lines[index].trim().is_empty() || lines[index].starts_with(char::is_whitespace)) {
                block.push(lines[index].trim());
                index += 1;
            }
            let joiner = if value.starts_with('>') { " " } else { "\n" };
            metadata.insert(key.to_string(), block.join(joiner));
            continue;
        }
        metadata.insert(key.to_string(), clean_scalar(value));
        index += 1;
    }
    (metadata, lines[end + 1..].join("\n"))
}

pub(crate) fn read_text_limited(path: &Path) -> Result<String> {
    let metadata = fs::metadata(path)?;
    let length = metadata.len().min(MAX_TEXT_BYTES as u64 + 1) as usize;
    let mut data = Vec::with_capacity(length);
    fs::File::open(path)?.take(length as u64).read_to_end(&mut data)?;
    let truncated = data.len() > MAX_TEXT_BYTES;
    data.truncate(MAX_TEXT_BYTES);
    let mut text = String::from_utf8_lossy(&data).into_owned();
    if truncated {
        text.push_str("\n\n[预览已截断：文件超过 2 MB]");
    }
    Ok(text)
}

/// 原子化写入文本文件（先写临时文件再替换）。
pub fn save_text_file(path: &Path, text: &str) -> Result<()> {
    let name = path.file_name().and_then(|value| value.to_str()).context("无效文件名")?;
    let temp = path.with_file_name(format!(".{name}.skm-tmp"));
    fs::write(&temp, text.as_bytes()).with_context(|| format!("写入失败: {}", temp.display()))?;
    if let Err(exc) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(anyhow!("保存失败: {exc}"));
    }
    Ok(())
}

fn folder_stats(folder: &Path) -> (usize, u64) {
    let mut count = 0usize;
    let mut size = 0u64;
    for entry in WalkDir::new(folder)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !entry.file_type().is_dir() || !is_ignored(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| entry.ok())
    {
        if entry.file_type().is_dir() && entry.path() != folder {
            continue;
        }
        if let Ok(metadata) = entry.metadata() {
            if entry.file_type().is_symlink() {
                count += 1;
            } else if metadata.is_file() {
                count += 1;
                size += metadata.len();
            }
        }
    }
    (count, size)
}

pub(crate) fn fallback_description(body: &str) -> String {
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == "---" {
            continue;
        }
        let cleaned: String = line
            .chars()
            .filter(|ch| !matches!(ch, '`' | '*' | '_' | '>' | '[' | ']'))
            .collect();
        return cleaned.chars().take(220).collect();
    }
    String::new()
}

pub(crate) fn modified_time(path: &Path) -> DateTime<Local> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .map(|time| DateTime::<Local>::from(SystemTime::from(time)))
        .unwrap_or_else(Local::now)
}

fn make_skill(folder: &Path, root: &Path, source: &Source, agent_name: &str) -> Skill {
    let skill_file = find_skill_file(folder);
    let mut raw_text = String::new();
    let mut body_text = String::new();
    let mut metadata = BTreeMap::new();
    let mut error = String::new();
    match skill_file {
        Some(path) => match read_text_limited(&path) {
            Ok(text) => {
                (metadata, body_text) = parse_frontmatter(&text);
                raw_text = text;
            }
            Err(exc) => error = format!("无法读取 SKILL.md: {exc}"),
        },
        None => error = "未找到 SKILL.md".into(),
    }
    let folder_name = folder
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_string();
    let folder_lower = folder_name.to_lowercase();
    let disabled = folder_lower.ends_with(DISABLED_SUFFIX);
    let base_name = if disabled {
        &folder_name[..folder_name.len() - DISABLED_SUFFIX.len()]
    } else {
        &folder_name
    };
    let name = metadata
        .get("name")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .unwrap_or(base_name)
        .to_string();
    let description = metadata
        .get("description")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback_description(&body_text));
    let (file_count, size_bytes) = folder_stats(folder);
    let modified_at = modified_time(folder);
    let relative_path = folder
        .strip_prefix(root)
        .unwrap_or(folder)
        .to_string_lossy()
        .into_owned();
    let is_symlink = fs::symlink_metadata(folder)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false);
    let id = format!("{}|{}", source.id, path_key(folder));
    Skill {
        id,
        name,
        folder_name,
        path: folder.to_path_buf(),
        root: root.to_path_buf(),
        source_id: source.id.clone(),
        source_name: source.name.clone(),
        agent_name: if agent_name.is_empty() {
            source.name.clone()
        } else {
            agent_name.to_string()
        },
        scope: source.scope_label(),
        description,
        metadata,
        raw_text,
        body_text,
        disabled,
        file_count,
        size_bytes,
        modified_at,
        relative_path,
        is_symlink,
        error,
    }
}

pub(crate) fn scan_root(root: &Path, source: &Source, agent_name: &str) -> (Vec<Skill>, String) {
    if !root.exists() {
        return (Vec::new(), "目录不存在".into());
    }
    if !root.is_dir() {
        return (Vec::new(), "路径不是文件夹".into());
    }
    if find_skill_file(root).is_some() {
        return (vec![make_skill(root, root, source, agent_name)], String::new());
    }
    let mut skills = Vec::new();
    let mut errors = Vec::new();
    let mut visited = 0usize;
    scan_directory(root, root, source, agent_name, 0, &mut visited, &mut skills, &mut errors);
    skills.sort_by(|left, right| left.relative_path.to_lowercase().cmp(&right.relative_path.to_lowercase()));
    (skills, errors.join("；"))
}

#[allow(clippy::too_many_arguments)]
fn scan_directory(
    folder: &Path,
    root: &Path,
    source: &Source,
    agent_name: &str,
    depth: usize,
    visited: &mut usize,
    skills: &mut Vec<Skill>,
    errors: &mut Vec<String>,
) {
    *visited += 1;
    if *visited > MAX_SCAN_DIRS {
        errors.push("扫描目录过多，已停止递归".into());
        return;
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(exc) => {
            errors.push(exc.to_string());
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored(&name) {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(exc) => {
                errors.push(exc.to_string());
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            if path.is_dir() && find_skill_file(&path).is_some() {
                skills.push(make_skill(&path, root, source, agent_name));
            }
            continue;
        }
        if !metadata.is_dir() {
            continue;
        }
        if find_skill_file(&path).is_some() {
            skills.push(make_skill(&path, root, source, agent_name));
            continue;
        }
        if depth < MAX_SCAN_DEPTH {
            scan_directory(&path, root, source, agent_name, depth + 1, visited, skills, errors);
        }
    }
}

pub fn scan_source(source: &Source) -> ScanOutcome {
    let mut outcome = ScanOutcome {
        source: source.clone(),
        skills: Vec::new(),
        rules: Vec::new(),
        message: String::new(),
        error: String::new(),
    };
    if !source.enabled {
        outcome.message = "已停用扫描".into();
        return outcome;
    }
    let (skill_roots, rule_locations) = source_locations(source);
    let mut messages = Vec::new();
    for (root, agent_name) in skill_roots {
        let (skills, message) = scan_root(&root, source, &agent_name);
        outcome.skills.extend(skills);
        if !message.is_empty() {
            messages.push(message);
        }
    }
    for (location, agent_name) in rule_locations {
        scan_rule_location(&location, source, &agent_name, &mut outcome.rules);
    }
    outcome.message = messages.join("；");
    outcome
}

pub fn scan_sources(sources: &[Source]) -> ScanResult {
    let mut outcomes: Vec<ScanOutcome> = sources.iter().map(scan_source).collect();
    // 多个 Agent 可能共用同一个规则文件（如 GEMINI.md / AGENTS.md），按路径去重
    let mut seen = HashSet::new();
    for outcome in &mut outcomes {
        outcome.rules.retain(|rule| seen.insert(path_key(&rule.path)));
    }
    ScanResult { outcomes }
}

pub fn skill_files(skill: &Skill) -> Vec<FileEntry> {
    let mut files = Vec::new();
    for entry in WalkDir::new(&skill.path).follow_links(false).max_depth(6) {
        let Ok(entry) = entry else { continue };
        if entry.path() == skill.path {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(&skill.path)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .into_owned();
        let metadata = entry.metadata().ok();
        files.push(FileEntry {
            relative,
            is_dir: entry.file_type().is_dir(),
            size: metadata.as_ref().map(|item| item.len()).unwrap_or(0),
        });
        if files.len() >= 2000 {
            break;
        }
    }
    files.sort_by(|left, right| left.relative.to_lowercase().cmp(&right.relative.to_lowercase()));
    files
}

pub fn validate_folder_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("名称不能为空");
    }
    if name == "." || name == ".." {
        bail!("名称不能是 . 或 ..");
    }
    if name.chars().count() > 100 {
        bail!("名称不能超过 100 个字符");
    }
    if name.chars().any(|ch| matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()) {
        bail!("名称不能包含 \\ / : * ? \" < > | 等字符");
    }
    if name.ends_with([' ', '.']) {
        bail!("名称不能以空格或句点结尾");
    }
    let stem = name.split('.').next().unwrap_or(name).to_lowercase();
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .and_then(|value| value.parse::<u8>().ok())
                .map(|value| (1..=9).contains(&value))
                .unwrap_or(false)
        });
    if reserved {
        bail!("{stem} 是 Windows 保留名称");
    }
    Ok(name.to_string())
}

pub fn sanitize_folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control() {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.', '-']);
    let mut result = String::new();
    let mut last_dash = false;
    for ch in cleaned.chars() {
        if ch == '-' {
            if !last_dash {
                result.push(ch);
            }
            last_dash = true;
        } else {
            result.push(ch);
            last_dash = false;
        }
    }
    let result: String = result.chars().take(100).collect();
    if result.trim_matches([' ', '.', '-']).is_empty() {
        "skill".into()
    } else {
        result
    }
}

pub fn unique_destination(root: &Path, desired: &str) -> PathBuf {
    let candidate = root.join(desired);
    if !candidate.exists() {
        return candidate;
    }
    for index in 2..10000 {
        let candidate = root.join(format!("{desired}-{index}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    root.join(format!("{desired}-{}", Local::now().timestamp_millis()))
}

fn copy_dir_all(source: &Path, destination: &Path) -> Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let target = destination.join(entry.file_name());
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            if path.is_dir() {
                copy_dir_all(&path, &target)?;
            } else {
                fs::copy(&path, &target).with_context(|| format!("复制失败: {}", path.display()))?;
            }
        } else if metadata.is_dir() {
            copy_dir_all(&path, &target)?;
        } else {
            fs::copy(&path, &target).with_context(|| format!("复制失败: {}", path.display()))?;
        }
    }
    Ok(())
}

pub fn import_skill_folder(source: &Path, destination_root: &Path, move_folder: bool) -> Result<PathBuf> {
    if find_skill_file(source).is_none() {
        bail!("所选文件夹中未找到 SKILL.md");
    }
    let folder_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("skill");
    let folder_name = sanitize_folder_name(folder_name);
    fs::create_dir_all(destination_root)?;
    let destination = unique_destination(destination_root, &folder_name);
    if move_folder {
        fs::rename(source, &destination).with_context(|| {
            format!(
                "移动失败。若跨磁盘，请先复制到目标目录，再删除原文件夹。{} -> {}",
                source.display(),
                destination.display()
            )
        })?;
    } else {
        copy_dir_all(source, &destination)?;
    }
    Ok(destination)
}

pub fn copy_skill(skill: &Skill, destination_root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(destination_root)?;
    let desired = sanitize_folder_name(&skill.folder_name);
    let destination = unique_destination(destination_root, &desired);
    copy_dir_all(&skill.path, &destination)?;
    Ok(destination)
}

pub fn rename_skill(skill: &Skill, new_name: &str) -> Result<PathBuf> {
    let new_name = validate_folder_name(new_name)?;
    let parent = skill.path.parent().context("无法确定 Skill 父目录")?;
    let target_name = if skill.disabled {
        format!("{new_name}{DISABLED_SUFFIX}")
    } else {
        new_name
    };
    let destination = parent.join(target_name);
    if destination.exists() {
        bail!("目标名称已存在: {}", destination.display());
    }
    fs::rename(&skill.path, &destination)?;
    Ok(destination)
}

/// 通过追加 / 去掉 `.disabled` 后缀切换启用状态（文件和文件夹通用）。
pub fn set_path_disabled(path: &Path, disabled: bool) -> Result<PathBuf> {
    let name = path.file_name().and_then(|value| value.to_str()).context("无效名称")?;
    let lower = name.to_lowercase();
    let currently_disabled = lower.ends_with(DISABLED_SUFFIX);
    if currently_disabled == disabled {
        return Ok(path.to_path_buf());
    }
    let parent = path.parent().context("无法确定父目录")?;
    let destination = if disabled {
        parent.join(format!("{name}{DISABLED_SUFFIX}"))
    } else {
        parent.join(&name[..name.len() - DISABLED_SUFFIX.len()])
    };
    if destination.exists() {
        bail!("目标名称已存在: {}", destination.display());
    }
    fs::rename(path, &destination)?;
    Ok(destination)
}

pub fn set_skill_disabled(skill: &Skill, disabled: bool) -> Result<PathBuf> {
    set_path_disabled(&skill.path, disabled)
}

pub fn delete_skill(skill: &Skill) -> Result<()> {
    trash::delete(&skill.path).map_err(|exc| anyhow!("移入回收站失败: {exc}"))
}

pub fn open_path(path: &Path) -> Result<()> {
    open::that(path).map_err(|exc| anyhow!("打开失败: {exc}"))
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
pub(crate) fn test_source(root: &Path) -> Source {
    Source {
        id: "test".into(),
        name: "Test".into(),
        path: root.to_string_lossy().into_owned(),
        rules_path: String::new(),
        kind: SourceKind::Custom,
        enabled: true,
        builtin: false,
        agent_id: String::new(),
        note: String::new(),
        project_specs: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_skill_frontmatter() {
        let text = "---\nname: demo\ndescription: >-\n  first line\n  second line\n---\n# Demo\n";
        let (metadata, body) = parse_frontmatter(text);
        assert_eq!(metadata.get("name").map(String::as_str), Some("demo"));
        assert_eq!(metadata.get("description").map(String::as_str), Some("first line second line"));
        assert!(body.contains("# Demo"));
    }

    #[test]
    fn scans_nested_and_disabled_skills() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("skills");
        let active = root.join("group/active");
        let disabled = root.join("group/old.disabled");
        fs::create_dir_all(&active).unwrap();
        fs::create_dir_all(&disabled).unwrap();
        fs::write(active.join("SKILL.md"), "---\nname: active\ndescription: A\n---\n# Active\n").unwrap();
        fs::write(disabled.join("SKILL.md"), "---\nname: old\n---\n# Old\n").unwrap();
        let source = test_source(&root);
        let (skills, message) = scan_root(&root, &source, "Test");
        assert!(message.is_empty(), "{message}");
        assert_eq!(skills.len(), 2);
        assert!(skills.iter().any(|skill| skill.name == "active" && !skill.disabled));
        assert!(skills.iter().any(|skill| skill.name == "old" && skill.disabled));
    }

    #[test]
    fn builtin_agents_have_unique_ids() {
        assert_eq!(BUILTIN_AGENTS.len(), 25);
        let mut ids = HashSet::new();
        for agent in BUILTIN_AGENTS {
            assert!(ids.insert(agent.id));
        }
    }

    #[test]
    fn splits_multiple_paths() {
        assert_eq!(split_paths(" a ; b;\n c;; "), vec!["a", "b", "c"]);
    }

    #[test]
    fn custom_agent_scans_skills_and_rules() {
        let temp = tempfile::tempdir().unwrap();
        let skills = temp.path().join("my-skills/demo");
        fs::create_dir_all(&skills).unwrap();
        fs::write(skills.join("SKILL.md"), "---\nname: demo\n---\n").unwrap();
        let rules = temp.path().join("my-rules");
        fs::create_dir_all(&rules).unwrap();
        fs::write(rules.join("style.md"), "# Style\nUse tabs").unwrap();
        fs::write(rules.join("old.md.disabled"), "# Old").unwrap();
        fs::write(temp.path().join("MAIN.md"), "main rule").unwrap();
        let mut config = Config::default();
        config
            .add_custom_agent(&CustomAgentEntry {
                name: "Mine".into(),
                skills_path: temp.path().join("my-skills").to_string_lossy().into_owned(),
                rules_path: format!("{};{}", rules.display(), temp.path().join("MAIN.md").display()),
                ..Default::default()
            })
            .unwrap();
        let sources: Vec<Source> = all_sources(&config)
            .into_iter()
            .filter(|source| source.kind == SourceKind::Agent)
            .collect();
        assert_eq!(sources.len(), 1);
        let result = scan_sources(&sources);
        assert_eq!(result.skills().len(), 1);
        let rules = result.rules();
        assert_eq!(rules.len(), 3, "{rules:?}");
        assert!(rules.iter().any(|rule| rule.disabled));
    }

    #[test]
    fn validates_windows_folder_names() {
        assert_eq!(validate_folder_name("  demo  ").unwrap(), "demo");
        assert!(validate_folder_name("bad/name").is_err());
        assert!(validate_folder_name("CON").is_err());
        assert_eq!(validate_folder_name("trailing ").unwrap(), "trailing");
        assert_eq!(sanitize_folder_name("bad/name:*?\"<>|"), "bad-name");
    }
}

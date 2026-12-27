use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Local};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::core::{
    fallback_description, is_ignored, modified_time, parse_frontmatter, path_key, read_text_limited,
    set_path_disabled, validate_folder_name, Source, DISABLED_SUFFIX, MAX_SCAN_DEPTH, MAX_SCAN_DIRS,
};

const RULE_EXTENSIONS: &[&str] = &[
    "md",
    "mdc",
    "txt",
    "rules",
    "instructions",
    "prompt",
    "yaml",
    "yml",
    "json",
];

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub file_name: String,
    pub path: PathBuf,
    pub root: PathBuf,
    pub source_id: String,
    pub source_name: String,
    pub agent_name: String,
    pub scope: &'static str,
    pub kind_label: &'static str,
    pub description: String,
    pub metadata: BTreeMap<String, String>,
    pub raw_text: String,
    pub body_text: String,
    pub disabled: bool,
    pub size_bytes: u64,
    pub modified_at: DateTime<Local>,
    pub relative_path: String,
    pub is_symlink: bool,
    pub error: String,
}

impl Rule {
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

    /// 如果前端元数据里写了 trigger / alwaysApply / globs，拼出一个简洁摘要标签。
    pub fn trigger_summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(trigger) = self.metadata.get("trigger").filter(|v| !v.is_empty()) {
            parts.push(format!("trigger: {trigger}"));
        }
        if let Some(always) = self.metadata.get("alwaysApply").filter(|v| !v.is_empty()) {
            parts.push(format!("alwaysApply: {always}"));
        }
        if let Some(globs) = self.metadata.get("globs").filter(|v| !v.is_empty()) {
            parts.push(format!("globs: {globs}"));
        }
        parts.join(" · ")
    }
}

fn strip_disabled(name: &str) -> (&str, bool) {
    let lower = name.to_lowercase();
    if lower.ends_with(DISABLED_SUFFIX) {
        (&name[..name.len() - DISABLED_SUFFIX.len()], true)
    } else {
        (name, false)
    }
}

fn is_rule_file_name(name: &str) -> bool {
    if name.ends_with(".skm-tmp") || name.starts_with("._") {
        return false;
    }
    let (base, _) = strip_disabled(name);
    if base.is_empty() {
        return false;
    }
    let lower = base.to_lowercase();
    if matches!(
        lower.as_str(),
        ".cursorrules" | ".windsurfrules" | ".roorules" | ".goosehints" | "agents.md" | "claude.md" | "gemini.md" | "qwen.md"
    ) {
        return true;
    }
    match Path::new(base).extension().and_then(|ext| ext.to_str()) {
        Some(ext) => RULE_EXTENSIONS.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)),
        None => base.starts_with('.'),
    }
}

fn first_heading(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let title = rest.trim_start_matches('#').trim();
            if !title.is_empty() {
                return Some(title.chars().take(80).collect());
            }
        }
    }
    None
}

fn make_rule(
    file: &Path,
    root: &Path,
    source: &Source,
    agent_name: &str,
    kind_label: &'static str,
) -> Rule {
    let mut raw_text = String::new();
    let mut body_text = String::new();
    let mut metadata = BTreeMap::new();
    let mut error = String::new();

    match read_text_limited(file) {
        Ok(text) => {
            (metadata, body_text) = parse_frontmatter(&text);
            raw_text = text;
        }
        Err(exc) => error = format!("无法读取规则文件: {exc}"),
    }

    let file_name = file
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_string();
    let (base_name, disabled) = strip_disabled(&file_name);
    let stem = Path::new(base_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or(base_name);

    let name = metadata
        .get("name")
        .or_else(|| metadata.get("title"))
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if matches!(
                base_name.to_lowercase().as_str(),
                "gemini.md" | "claude.md" | "claude.local.md" | "agents.md" | "qwen.md" | "copilot-instructions.md"
            ) {
                Some(base_name.to_string())
            } else {
                first_heading(&body_text).filter(|_| stem.eq_ignore_ascii_case("readme"))
            }
        })
        .unwrap_or_else(|| stem.to_string());

    let description = metadata
        .get("description")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback_description(&body_text));

    let metadata_fs = fs::metadata(file);
    let size_bytes = metadata_fs.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified_at = modified_time(file);
    let relative_path = file
        .strip_prefix(root)
        .ok()
        .filter(|rel| !rel.as_os_str().is_empty())
        .map(|rel| rel.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.clone());
    let is_symlink = fs::symlink_metadata(file)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let id = format!("rule|{}|{}", source.id, path_key(file));

    Rule {
        id,
        name,
        file_name,
        path: file.to_path_buf(),
        root: root.to_path_buf(),
        source_id: source.id.clone(),
        source_name: source.name.clone(),
        agent_name: if agent_name.is_empty() {
            source.name.clone()
        } else {
            agent_name.to_string()
        },
        scope: source.scope_label(),
        kind_label,
        description,
        metadata,
        raw_text,
        body_text,
        disabled,
        size_bytes,
        modified_at,
        relative_path,
        is_symlink,
        error,
    }
}

pub fn scan_rule_location(
    location: &Path,
    source: &Source,
    agent_name: &str,
    rules: &mut Vec<Rule>,
) {
    if location.is_file() {
        let root = location.parent().unwrap_or(location);
        rules.push(make_rule(location, root, source, agent_name, "单文件规则"));
        return;
    }

    if !location.exists() {
        if let Some(name) = location.file_name().and_then(|v| v.to_str()) {
            let disabled_path = location.with_file_name(format!("{name}{DISABLED_SUFFIX}"));
            if disabled_path.is_file() {
                let root = disabled_path.parent().unwrap_or(&disabled_path);
                rules.push(make_rule(&disabled_path, root, source, agent_name, "单文件规则"));
            }
        }
        return;
    }

    if !location.is_dir() {
        return;
    }

    let mut visited = 0usize;
    let mut found = Vec::new();
    scan_rule_dir(location, location, source, agent_name, 0, &mut visited, &mut found);
    found.sort_by(|a, b| a.relative_path.to_lowercase().cmp(&b.relative_path.to_lowercase()));
    rules.extend(found);
}

fn scan_rule_dir(
    folder: &Path,
    root: &Path,
    source: &Source,
    agent_name: &str,
    depth: usize,
    visited: &mut usize,
    rules: &mut Vec<Rule>,
) {
    *visited += 1;
    if *visited > MAX_SCAN_DIRS {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored(&name) {
            continue;
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            if path.is_file() && is_rule_file_name(&name) {
                rules.push(make_rule(&path, root, source, agent_name, "规则目录"));
            }
            continue;
        }
        if metadata.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                scan_rule_dir(&path, root, source, agent_name, depth + 1, visited, rules);
            }
        } else if metadata.is_file() && is_rule_file_name(&name) {
            rules.push(make_rule(&path, root, source, agent_name, "规则目录"));
        }
    }
}

pub fn set_rule_disabled(rule: &Rule, disabled: bool) -> Result<PathBuf> {
    set_path_disabled(&rule.path, disabled)
}

pub fn rename_rule(rule: &Rule, new_name: &str) -> Result<PathBuf> {
    let new_name = validate_folder_name(new_name)?;
    let parent = rule.path.parent().context("无法确定规则父目录")?;
    let target_name = if rule.disabled && !new_name.to_lowercase().ends_with(DISABLED_SUFFIX) {
        format!("{new_name}{DISABLED_SUFFIX}")
    } else {
        new_name
    };
    let destination = parent.join(target_name);
    if destination.exists() {
        bail!("目标文件已存在: {}", destination.display());
    }
    fs::rename(&rule.path, &destination)?;
    Ok(destination)
}

pub fn delete_rule(rule: &Rule) -> Result<()> {
    trash::delete(&rule.path).map_err(|exc| anyhow!("移入回收站失败: {exc}"))
}

fn unique_file_destination(root: &Path, desired_file_name: &str) -> PathBuf {
    let candidate = root.join(desired_file_name);
    if !candidate.exists() {
        return candidate;
    }
    let (base, disabled) = strip_disabled(desired_file_name);
    let suffix = if disabled { DISABLED_SUFFIX } else { "" };
    let path_obj = Path::new(base);
    let stem = path_obj.file_stem().and_then(|v| v.to_str()).unwrap_or(base);
    let ext = path_obj
        .extension()
        .and_then(|v| v.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for index in 2..10000 {
        let name = format!("{stem}-{index}{ext}{suffix}");
        let candidate = root.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    root.join(format!("{stem}-{}{ext}{suffix}", Local::now().timestamp_millis()))
}

pub fn copy_rule(rule: &Rule, destination_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(destination_dir)?;
    let destination = unique_file_destination(destination_dir, &rule.file_name);
    fs::copy(&rule.path, &destination)
        .with_context(|| format!("复制规则失败: {}", rule.path.display()))?;
    Ok(destination)
}

pub fn import_rule_file(source_file: &Path, destination_dir: &Path, move_file: bool) -> Result<PathBuf> {
    if !source_file.is_file() {
        bail!("请选择有效的规则文件");
    }
    let file_name = source_file
        .file_name()
        .and_then(|v| v.to_str())
        .context("无效文件名")?;
    fs::create_dir_all(destination_dir)?;
    let destination = unique_file_destination(destination_dir, file_name);
    if move_file {
        fs::rename(source_file, &destination).with_context(|| {
            format!(
                "移动失败。若跨磁盘，请使用复制方式。{} -> {}",
                source_file.display(),
                destination.display()
            )
        })?;
    } else {
        fs::copy(source_file, &destination)
            .with_context(|| format!("复制规则失败: {}", source_file.display()))?;
    }
    Ok(destination)
}

pub fn create_rule_file(destination_dir: &Path, file_name: &str, content: &str) -> Result<PathBuf> {
    let valid_name = validate_folder_name(file_name)?;
    let final_name = if Path::new(&valid_name).extension().is_none() && !valid_name.starts_with('.') {
        format!("{valid_name}.md")
    } else {
        valid_name
    };
    fs::create_dir_all(destination_dir)?;
    let destination = destination_dir.join(&final_name);
    if destination.exists() {
        bail!("该目录已存在同名规则文件: {}", destination.display());
    }
    fs::write(&destination, content.as_bytes())?;
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_source;

    #[test]
    fn scans_single_file_and_disabled_rule() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("CLAUDE.md");
        fs::write(&file, "# Project Rules\nAlways write tests").unwrap();
        let source = test_source(temp.path());
        let mut rules = Vec::new();
        scan_rule_location(&file, &source, "Claude Code", &mut rules);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "CLAUDE.md");
        assert!(!rules[0].disabled);

        let disabled = set_rule_disabled(&rules[0], true).unwrap();
        assert!(disabled.to_string_lossy().ends_with("CLAUDE.md.disabled"));

        let mut rescanned = Vec::new();
        scan_rule_location(&file, &source, "Claude Code", &mut rescanned);
        assert_eq!(rescanned.len(), 1);
        assert!(rescanned[0].disabled);
    }

    #[test]
    fn unique_file_keeps_extension() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("style.md"), "a").unwrap();
        let next = unique_file_destination(temp.path(), "style.md");
        assert_eq!(next.file_name().unwrap().to_str().unwrap(), "style-2.md");

        fs::write(temp.path().join("old.mdc.disabled"), "b").unwrap();
        let next_dis = unique_file_destination(temp.path(), "old.mdc.disabled");
        assert_eq!(next_dis.file_name().unwrap().to_str().unwrap(), "old-2.mdc.disabled");
    }
}

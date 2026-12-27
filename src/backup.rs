use anyhow::{Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::core::{sanitize_folder_name, Skill};
use crate::rules::Rule;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupItem {
    pub name: String,
    pub folder_name: String,
    pub source: String,
    pub agent: String,
    pub scope: String,
    pub original_path: String,
    pub disabled: bool,
    pub size_bytes: u64,
    pub file_count: usize,
    pub archive_root: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BackupManifest {
    pub application: String,
    pub version: String,
    pub created_at: String,
    pub backup_type: String,
    pub skill_count: usize,
    pub skills: Vec<BackupItem>,
}

pub fn app_dir() -> Result<PathBuf> {
    let executable = std::env::current_exe().context("无法确定程序位置")?;
    executable
        .parent()
        .map(Path::to_path_buf)
        .context("无法确定程序所在目录")
}

pub fn backup_dir() -> Result<PathBuf> {
    Ok(app_dir()?.join("skill-backup"))
}

pub fn ensure_backup_dir() -> Result<PathBuf> {
    let path = backup_dir()?;
    fs::create_dir_all(&path)
        .with_context(|| format!("无法创建备份目录: {}", path.display()))?;
    Ok(path)
}

fn timestamp() -> String {
    Local::now().format("%Y%m%d-%H%M%S-%.3f").to_string()
}

fn backup_item(skill: &Skill, archive_root: String) -> BackupItem {
    BackupItem {
        name: skill.name.clone(),
        folder_name: skill.folder_name.clone(),
        source: skill.source_name.clone(),
        agent: skill.agent_name.clone(),
        scope: skill.scope.to_string(),
        original_path: skill.path.to_string_lossy().into_owned(),
        disabled: skill.disabled,
        size_bytes: skill.size_bytes,
        file_count: skill.file_count,
        archive_root,
    }
}

fn backup_rule_item(rule: &Rule, archive_root: String) -> BackupItem {
    BackupItem {
        name: rule.name.clone(),
        folder_name: rule.file_name.clone(),
        source: rule.source_name.clone(),
        agent: rule.agent_name.clone(),
        scope: rule.scope.to_string(),
        original_path: rule.path.to_string_lossy().into_owned(),
        disabled: rule.disabled,
        size_bytes: rule.size_bytes,
        file_count: 1,
        archive_root,
    }
}

fn add_tree(zip: &mut ZipWriter<File>, root: &Path, archive_root: &str, options: SimpleFileOptions) -> Result<()> {
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        let path = entry.path();
        if path == root || entry.file_type().is_dir() {
            continue;
        }
        if entry.file_type().is_symlink() {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .with_context(|| format!("无法计算相对路径: {}", path.display()))?;
        let relative = relative.to_string_lossy().replace('\\', "/");
        let name = format!("{archive_root}/{relative}");
        zip.start_file(name, options)
            .with_context(|| format!("无法写入 ZIP 条目: {}", relative))?;
        let mut input = File::open(path).with_context(|| format!("无法读取: {}", path.display()))?;
        io::copy(&mut input, zip).with_context(|| format!("无法压缩: {}", path.display()))?;
    }
    Ok(())
}

fn add_single_file(zip: &mut ZipWriter<File>, file_path: &Path, archive_name: &str, options: SimpleFileOptions) -> Result<()> {
    zip.start_file(archive_name, options)
        .with_context(|| format!("无法写入 ZIP 条目: {archive_name}"))?;
    let mut input = File::open(file_path).with_context(|| format!("无法读取: {}", file_path.display()))?;
    io::copy(&mut input, zip).with_context(|| format!("无法压缩: {}", file_path.display()))?;
    Ok(())
}

fn write_manifest(zip: &mut ZipWriter<File>, manifest: &BackupManifest, options: SimpleFileOptions) -> Result<()> {
    zip.start_file("manifest.json", options)?;
    let data = serde_json::to_vec_pretty(manifest)?;
    zip.write_all(&data)?;
    Ok(())
}

fn create_archive(path: &Path, skills: &[(Skill, String)], backup_type: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(path).with_context(|| format!("无法创建备份文件: {}", path.display()))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let items: Vec<BackupItem> = skills
        .iter()
        .map(|(skill, root)| backup_item(skill, root.clone()))
        .collect();
    for (skill, archive_root) in skills {
        add_tree(&mut zip, &skill.path, archive_root, options)?;
    }
    let manifest = BackupManifest {
        application: "SkillManager".into(),
        version: APP_VERSION.into(),
        created_at: Local::now().to_rfc3339(),
        backup_type: backup_type.into(),
        skill_count: items.len(),
        skills: items,
    };
    write_manifest(&mut zip, &manifest, options)?;
    zip.finish().context("无法完成 ZIP 备份")?;
    Ok(())
}

fn create_rule_archive(path: &Path, rules: &[(Rule, String)], backup_type: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(path).with_context(|| format!("无法创建备份文件: {}", path.display()))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let items: Vec<BackupItem> = rules
        .iter()
        .map(|(rule, archive_name)| backup_rule_item(rule, archive_name.clone()))
        .collect();
    for (rule, archive_name) in rules {
        add_single_file(&mut zip, &rule.path, archive_name, options)?;
    }
    let manifest = BackupManifest {
        application: "SkillManager".into(),
        version: APP_VERSION.into(),
        created_at: Local::now().to_rfc3339(),
        backup_type: backup_type.into(),
        skill_count: items.len(),
        skills: items,
    };
    write_manifest(&mut zip, &manifest, options)?;
    zip.finish().context("无法完成 ZIP 备份")?;
    Ok(())
}

pub fn backup_skill(skill: &Skill) -> Result<PathBuf> {
    let directory = ensure_backup_dir()?;
    let safe_name = sanitize_folder_name(&skill.name);
    let path = directory.join(format!("{safe_name}-{}.zip", timestamp()));
    let archive_root = sanitize_folder_name(&skill.folder_name);
    create_archive(&path, &[(skill.clone(), archive_root)], "single")?;
    Ok(path)
}

pub fn backup_skills(skills: &[Skill]) -> Result<PathBuf> {
    if skills.is_empty() {
        anyhow::bail!("当前列表没有可备份的 Skill");
    }
    let directory = ensure_backup_dir()?;
    let path = directory.join(format!("skill-backup-{}.zip", timestamp()));
    let entries: Vec<(Skill, String)> = skills
        .iter()
        .enumerate()
        .map(|(index, skill)| {
            let folder = sanitize_folder_name(&skill.folder_name);
            (skill.clone(), format!("skills/{index:03}-{folder}"))
        })
        .collect();
    create_archive(&path, &entries, "list")?;
    Ok(path)
}

pub fn export_skill(skill: &Skill, path: &Path) -> Result<()> {
    let archive_root = sanitize_folder_name(&skill.folder_name);
    create_archive(path, &[(skill.clone(), archive_root)], "export")?;
    Ok(())
}

pub fn backup_rule(rule: &Rule) -> Result<PathBuf> {
    let directory = ensure_backup_dir()?;
    let safe_name = sanitize_folder_name(&rule.name);
    let path = directory.join(format!("rule-{safe_name}-{}.zip", timestamp()));
    let archive_name = sanitize_folder_name(&rule.file_name);
    create_rule_archive(&path, &[(rule.clone(), archive_name)], "rule_single")?;
    Ok(path)
}

pub fn backup_rules(rules: &[Rule]) -> Result<PathBuf> {
    if rules.is_empty() {
        anyhow::bail!("当前列表没有可备份的 Rule");
    }
    let directory = ensure_backup_dir()?;
    let path = directory.join(format!("rule-backup-{}.zip", timestamp()));
    let entries: Vec<(Rule, String)> = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let name = sanitize_folder_name(&rule.file_name);
            (rule.clone(), format!("rules/{index:03}-{name}"))
        })
        .collect();
    create_rule_archive(&path, &entries, "rule_list")?;
    Ok(path)
}

pub fn export_rule(rule: &Rule, path: &Path) -> Result<()> {
    let archive_name = sanitize_folder_name(&rule.file_name);
    create_rule_archive(path, &[(rule.clone(), archive_name)], "rule_export")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{scan_root, test_source};
    use std::io::Read;

    fn sample_skill(temp: &Path) -> Skill {
        let root = temp.join("skills");
        let folder = root.join("demo");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"), "---\nname: demo\ndescription: demo\n---\n# Demo\n").unwrap();
        fs::write(folder.join("helper.txt"), "hello").unwrap();
        let source = test_source(&root);
        let (skills, message) = scan_root(&root, &source, "Test");
        assert!(message.is_empty(), "{message}");
        skills.into_iter().next().unwrap()
    }

    #[test]
    fn archive_contains_manifest_and_skill_files() {
        let temp = tempfile::tempdir().unwrap();
        let skill = sample_skill(temp.path());
        let archive_path = temp.path().join("backup.zip");
        create_archive(&archive_path, &[(skill, "demo".into())], "test").unwrap();
        let file = File::open(&archive_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("demo/SKILL.md").is_ok());
        assert!(archive.by_name("demo/helper.txt").is_ok());
        let mut manifest = String::new();
        archive.by_name("manifest.json").unwrap().read_to_string(&mut manifest).unwrap();
        let manifest: BackupManifest = serde_json::from_str(&manifest).unwrap();
        assert_eq!(manifest.skill_count, 1);
        assert_eq!(manifest.skills[0].name, "demo");
    }

    #[test]
    fn default_backup_directory_is_inside_app_directory() {
        let app = app_dir().unwrap();
        let backups = backup_dir().unwrap();
        assert_eq!(backups.parent().unwrap(), app);
        assert_eq!(backups.file_name().unwrap(), "skill-backup");
    }
}

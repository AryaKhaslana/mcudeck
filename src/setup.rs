use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupAction {
    Configured,
    AlreadyConfigured,
    WouldConfigure,
    SkippedNotInstalled,
}

#[derive(Debug, Clone)]
pub struct AgentSetupOutcome {
    pub agent: String,
    pub path: PathBuf,
    pub action: SetupAction,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn default_binary_command() -> String {
    if let Ok(exe) = std::env::current_exe()
        && let Some(s) = exe.to_str()
    {
        return s.to_string();
    }
    "mcudeck".to_string()
}

/// Merge `mcpServers.mcudeck` into a JSON config file while preserving all existing keys.
pub fn configure_json_mcp(
    path: &Path,
    bin_cmd: &str,
    dry_run: bool,
) -> Result<SetupAction, String> {
    let mut root: Value = if path.exists() {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        if raw.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid JSON in {}: {e}", path.display()))?
        }
    } else {
        json!({})
    };

    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("Expected JSON object in {}", path.display()))?;

    let entry = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let servers = entry
        .as_object_mut()
        .ok_or_else(|| format!("mcpServers is not an object in {}", path.display()))?;

    let desired = json!({
        "command": bin_cmd,
        "args": ["mcp"]
    });

    if servers.get("mcudeck") == Some(&desired) {
        return Ok(SetupAction::AlreadyConfigured);
    }

    if dry_run {
        return Ok(SetupAction::WouldConfigure);
    }

    servers.insert("mcudeck".to_string(), desired);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    if path.exists() {
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak-mcudeck");
        let _ = fs::copy(path, PathBuf::from(bak));
    }

    let formatted = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    fs::write(path, format!("{formatted}\n"))
        .map_err(|e| format!("Failed writing {}: {e}", path.display()))?;

    Ok(SetupAction::Configured)
}

/// Merge `mcp_servers.mcudeck` into Hermes `config.yaml` cleanly without disturbing existing YAML.
pub fn configure_hermes_yaml(
    path: &Path,
    bin_cmd: &str,
    dry_run: bool,
) -> Result<SetupAction, String> {
    if !path.exists() {
        return Ok(SetupAction::SkippedNotInstalled);
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;

    if raw.contains("  mcudeck:") && raw.contains("mcp_servers:") {
        return Ok(SetupAction::AlreadyConfigured);
    }

    if dry_run {
        return Ok(SetupAction::WouldConfigure);
    }

    let mut bak = path.as_os_str().to_os_string();
    bak.push(".bak-mcudeck");
    let _ = fs::copy(path, PathBuf::from(bak));

    let block = format!("  mcudeck:\n    command: {bin_cmd}\n    args:\n      - mcp\n");
    let updated = if let Some(idx) = raw.find("mcp_servers:\n") {
        let insert_at = idx + "mcp_servers:\n".len();
        let mut out = String::with_capacity(raw.len() + block.len());
        out.push_str(&raw[..insert_at]);
        out.push_str(&block);
        out.push_str(&raw[insert_at..]);
        out
    } else if raw.contains("mcp_servers: {}") {
        raw.replacen("mcp_servers: {}", &format!("mcp_servers:\n{block}"), 1)
    } else {
        let mut out = raw;
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\nmcp_servers:\n");
        out.push_str(&block);
        out
    };

    fs::write(path, updated).map_err(|e| format!("Failed writing {}: {e}", path.display()))?;
    Ok(SetupAction::Configured)
}

pub fn run_auto_setup(custom_bin: Option<&str>, dry_run: bool) -> Result<Vec<AgentSetupOutcome>, String> {
    let home = home_dir().ok_or_else(|| "Cannot determine HOME / USERPROFILE directory".to_string())?;
    let bin = custom_bin
        .map(ToOwned::to_owned)
        .unwrap_or_else(default_binary_command);

    let mut results = Vec::new();

    // 1. Claude Code ($CLAUDE_CONFIG_DIR/.claude.json or ~/.claude.json)
    let claude_path = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(|d| PathBuf::from(d).join(".claude.json"))
        .unwrap_or_else(|| home.join(".claude.json"));
    let claude_action = if claude_path.exists()
        || claude_path.parent().is_some_and(|p| p != home && p.exists())
    {
        configure_json_mcp(&claude_path, &bin, dry_run)?
    } else {
        SetupAction::SkippedNotInstalled
    };
    results.push(AgentSetupOutcome {
        agent: "Claude Code".to_string(),
        path: claude_path,
        action: claude_action,
    });

    // 2. Antigravity CLI (~/.gemini/config/mcp_config.json)
    let agy_dir = home.join(".gemini").join("config");
    let agy_path = agy_dir.join("mcp_config.json");
    let agy_action = if agy_path.exists() || agy_dir.exists() {
        configure_json_mcp(&agy_path, &bin, dry_run)?
    } else {
        SetupAction::SkippedNotInstalled
    };
    results.push(AgentSetupOutcome {
        agent: "Antigravity CLI".to_string(),
        path: agy_path,
        action: agy_action,
    });

    // 3. Hermes Agent ($HERMES_HOME/config.yaml or ~/.hermes/config.yaml)
    let hermes_path = std::env::var_os("HERMES_HOME")
        .map(|d| PathBuf::from(d).join("config.yaml"))
        .unwrap_or_else(|| home.join(".hermes").join("config.yaml"));
    let hermes_action = configure_hermes_yaml(&hermes_path, &bin, dry_run)?;
    results.push(AgentSetupOutcome {
        agent: "Hermes Agent".to_string(),
        path: hermes_path,
        action: hermes_action,
    });

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("mcudeck-setup-test-{nanos}-{name}"))
    }

    #[test]
    fn json_setup_merges_and_is_idempotent() {
        let path = temp_test_file("mcp.json");
        fs::write(&path, r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}}}"#).unwrap();

        let a1 = configure_json_mcp(&path, "mcudeck", false).unwrap();
        assert_eq!(a1, SetupAction::Configured);

        let a2 = configure_json_mcp(&path, "mcudeck", false).unwrap();
        assert_eq!(a2, SetupAction::AlreadyConfigured);

        let parsed: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["mcpServers"]["other"]["command"], "x");
        assert_eq!(parsed["mcpServers"]["mcudeck"]["command"], "mcudeck");

        let _ = fs::remove_file(&path);
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak-mcudeck");
        let _ = fs::remove_file(PathBuf::from(bak));
    }

    #[test]
    fn hermes_yaml_setup_merges_and_is_idempotent() {
        let path = temp_test_file("config.yaml");
        fs::write(&path, "model: default\nmcp_servers:\n  foo:\n    command: foo\n").unwrap();

        let a1 = configure_hermes_yaml(&path, "mcudeck", false).unwrap();
        assert_eq!(a1, SetupAction::Configured);

        let a2 = configure_hermes_yaml(&path, "mcudeck", false).unwrap();
        assert_eq!(a2, SetupAction::AlreadyConfigured);

        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("  mcudeck:\n    command: mcudeck"));
        assert!(content.contains("  foo:\n    command: foo"));

        let _ = fs::remove_file(&path);
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak-mcudeck");
        let _ = fs::remove_file(PathBuf::from(bak));
    }
}

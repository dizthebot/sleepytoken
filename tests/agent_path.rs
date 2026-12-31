#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

// A custom agent whose command starts with `~/` is found under HOME, like `~` in the rest of
// the config (#103).
#[test]
fn custom_agent_under_home_is_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    std::fs::create_dir(home.join("bin")).unwrap();
    let agent = home.join("bin").join("my-agent");
    std::fs::write(&agent, "#!/bin/sh\necho done\n").unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = home.join("config.toml");
    std::fs::write(
        &config,
        "[agents.mine]\ncommand = [\"~/bin/my-agent\", \"{prompt}\"]\n",
    )
    .unwrap();

    let output = common::sleepytoken(home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("xdg"))
        .env("SLEEPYTOKEN_HOME", home.join("state"))
        .env("PATH", home.join("no-programs"))
        .env("NO_COLOR", "1")
        .arg("--config")
        .arg(&config)
        .arg("status")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|l| l.trim_start().starts_with("mine "))
        .unwrap_or_else(|| panic!("no mine line in {stdout}"));
    assert!(!line.contains("not installed"), "{line}");
    assert!(line.contains("runs until mine says stop"), "{line}");
}

#[test]
fn status_says_why_gemini_is_missing_next_to_agy() {
    let status = |with_agy: bool, args: &[&str]| {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let bin = home.join("bin");
        std::fs::create_dir(&bin).unwrap();
        if with_agy {
            let agy = bin.join("agy");
            std::fs::write(&agy, "#!/bin/sh\necho '{}'\n").unwrap();
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = common::sleepytoken(home)
            .env("SLEEPYTOKEN_HOME", home.join("state"))
            .env("PATH", &bin)
            .env("NO_COLOR", "1")
            .arg("status")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let gemini = |stdout: &str| {
        let line = stdout
            .lines()
            .find(|l| l.trim_start().starts_with("gemini "));
        line.unwrap_or_else(|| panic!("no gemini line in {stdout}"))
            .trim()
            .to_string()
    };
    assert_eq!(
        gemini(&status(true, &[])),
        "gemini   not installed · personal Google accounts use agy"
    );
    assert_eq!(gemini(&status(false, &[])), "gemini   not installed");

    let json: serde_json::Value = serde_json::from_str(&status(true, &["--json"])).unwrap();
    let agents = json["agents"].as_array().unwrap();
    let agent = agents.iter().find(|a| a["name"] == "gemini").unwrap();
    assert_eq!(agent["installed"], false);
    assert_eq!(
        agent["note"],
        "not installed · personal Google accounts use agy"
    );
}

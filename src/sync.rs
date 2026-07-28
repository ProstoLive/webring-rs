use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use tokio::process::Command;

use crate::config::ServerConfig;
use crate::member::{Member, parse_members_file};

/// Per-invocation timeout for any single `git` subprocess, guarding against a
/// hung credential prompt or a stalled network connection wedging the sync
/// task forever.
const GIT_TIMEOUT: Duration = Duration::from_secs(60);

async fn run_git(args: &[&str], cwd: &Path) -> anyhow::Result<()> {
    let run = async {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("git {:?} failed: {}", args, stderr.trim());
        }
        Ok(())
    };

    tokio::time::timeout(GIT_TIMEOUT, run)
        .await
        .map_err(|_| anyhow::anyhow!("git {:?} timed out after {:?}", args, GIT_TIMEOUT))?
}

/// Clones the members repo into `config.clone_dir` if it isn't already a git
/// checkout there, then fetches and hard-resets to the remote branch tip.
///
/// The clone directory is treated as a disposable read-only mirror (hard-reset
/// rather than a plain `pull --ff-only`) so it stays robust against upstream
/// history rewrites like squash-merges on the members repo.
async fn ensure_synced(config: &ServerConfig) -> anyhow::Result<()> {
    let already_cloned = config.clone_dir.join(".git").is_dir();

    if !already_cloned {
        if let Some(parent) = config.clone_dir.parent() {
            tokio::fs::create_dir_all(parent).await.ok();
        }
        let dir = config
            .clone_dir
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("clone_dir is not valid UTF-8"))?;
        run_git(
            &[
                "clone",
                "--branch",
                &config.members_repo_branch,
                "--depth",
                "1",
                &config.members_repo_url,
                dir,
            ],
            Path::new("."),
        )
        .await?;
        return Ok(());
    }

    run_git(&["fetch", "origin", &config.members_repo_branch], &config.clone_dir).await?;
    run_git(
        &["reset", "--hard", &format!("origin/{}", config.members_repo_branch)],
        &config.clone_dir,
    )
    .await
}

/// Pulls the latest members repo state and parses the members file out of it.
/// Used both for the blocking initial sync at startup and each periodic tick.
pub async fn sync_once(config: &ServerConfig) -> anyhow::Result<Vec<Member>> {
    ensure_synced(config).await?;

    let members_path = config.clone_dir.join(&config.members_file_path);
    let contents = tokio::fs::read_to_string(&members_path)
        .await
        .map_err(|e| anyhow::anyhow!("reading {}: {e}", members_path.display()))?;

    parse_members_file(&contents)
}

/// Background task: periodically re-syncs the members repo and atomically
/// swaps in the freshly parsed member list. A failed sync (network blip, bad
/// parse) is logged and the previous snapshot keeps serving — a transient
/// error must never blank out the ring.
pub async fn sync_task(config: Arc<ServerConfig>, members: Arc<ArcSwap<Vec<Member>>>) {
    let mut interval = tokio::time::interval(Duration::from_secs(config.sync_interval_secs));
    // The first tick fires immediately; the caller already did a synchronous
    // initial sync before starting the server, so skip it here.
    interval.tick().await;

    loop {
        interval.tick().await;
        match sync_once(&config).await {
            Ok(new_members) => {
                tracing::info!(count = new_members.len(), "members repo synced");
                members.store(Arc::new(new_members));
            }
            Err(err) => {
                tracing::warn!(error = %err, "members repo sync failed, keeping previous snapshot");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command as StdCommand;

    fn init_fixture_repo(dir: &Path, members_toml: &str) {
        StdCommand::new("git").arg("init").arg("--initial-branch=main").arg(dir).status().unwrap();
        std::fs::write(dir.join("members.toml"), members_toml).unwrap();
        StdCommand::new("git").args(["-C"]).arg(dir).args(["config", "user.email", "test@example.com"]).status().unwrap();
        StdCommand::new("git").args(["-C"]).arg(dir).args(["config", "user.name", "Test"]).status().unwrap();
        StdCommand::new("git").args(["-C"]).arg(dir).args(["add", "."]).status().unwrap();
        StdCommand::new("git").args(["-C"]).arg(dir).args(["commit", "-m", "init"]).status().unwrap();
    }

    #[tokio::test]
    async fn syncs_from_local_fixture_repo_over_file_url() {
        let source = tempfile::tempdir().unwrap();
        init_fixture_repo(
            source.path(),
            r#"
                [[members]]
                name = "Alice"
                url = "https://alice.example.com/"
            "#,
        );

        let clone_target = tempfile::tempdir().unwrap();
        let config = ServerConfig {
            members_repo_url: format!("file://{}", source.path().display()),
            members_repo_branch: "main".to_string(),
            clone_dir: clone_target.path().join("checkout"),
            ..ServerConfig::default()
        };

        let members = sync_once(&config).await.unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].name, "Alice");

        // Simulate an upstream update and re-sync via the same clone dir.
        std::fs::write(
            source.path().join("members.toml"),
            r#"
                [[members]]
                name = "Alice"
                url = "https://alice.example.com/"

                [[members]]
                name = "Bob"
                url = "https://bob.example.com/"
            "#,
        )
        .unwrap();
        StdCommand::new("git").args(["-C"]).arg(source.path()).args(["add", "."]).status().unwrap();
        StdCommand::new("git").args(["-C"]).arg(source.path()).args(["commit", "-m", "add bob"]).status().unwrap();

        let members = sync_once(&config).await.unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[1].name, "Bob");
    }
}

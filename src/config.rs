use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use figment::Figment;
use figment::providers::{Env, Format, Serialized, Toml};
use serde::{Deserialize, Serialize};

/// This server's own local settings — distinct from `members.toml`, which
/// lives in the *external* repo and describes ring membership, not server
/// configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub ring_name: String,
    pub listen_addr: SocketAddr,
    /// Git URL of the external repo holding `members.toml`.
    pub members_repo_url: String,
    pub members_repo_branch: String,
    pub members_file_path: String,
    /// Local working directory the members repo is cloned/pulled into.
    pub clone_dir: PathBuf,
    pub sync_interval_secs: u64,
    pub health_check_interval_secs: u64,
    pub health_check_timeout_secs: u64,
    /// Consecutive failed health checks required before a member is flagged unhealthy.
    pub unhealthy_threshold: u32,
    /// This server's own public-facing URL (e.g. "https://ring.example.com"),
    /// no trailing slash. Used only to render a ready-to-copy widget-embed
    /// snippet on the catalog page — without it, joining members would have
    /// no way to know the widget script's URL except being told out of band.
    pub public_base_url: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            ring_name: "My Webring".to_string(),
            listen_addr: "0.0.0.0:8080".parse().unwrap(),
            members_repo_url: String::new(),
            members_repo_branch: "main".to_string(),
            members_file_path: "members.toml".to_string(),
            clone_dir: PathBuf::from("./data/members-repo"),
            sync_interval_secs: 300,
            health_check_interval_secs: 600,
            health_check_timeout_secs: 5,
            unhealthy_threshold: 3,
            public_base_url: None,
        }
    }
}

impl ServerConfig {
    /// Loads config from an optional TOML file layered under defaults, with
    /// `WEBRING_*` environment variables taking final precedence — idiomatic
    /// for containerized deploys where secrets/host-specific values come from
    /// env while the rest lives in a checked-in file.
    pub fn load(path: Option<&Path>) -> anyhow::Result<Self> {
        let mut figment = Figment::from(Serialized::defaults(ServerConfig::default()));

        if let Some(path) = path {
            figment = figment.merge(Toml::file(path));
        }

        figment = figment.merge(Env::prefixed("WEBRING_"));

        let config: ServerConfig = figment.extract()?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.members_repo_url.trim().is_empty(),
            "members_repo_url must be set (config file or WEBRING_MEMBERS_REPO_URL)"
        );
        anyhow::ensure!(self.sync_interval_secs > 0, "sync_interval_secs must be > 0");
        anyhow::ensure!(
            self.health_check_interval_secs > 0,
            "health_check_interval_secs must be > 0"
        );
        anyhow::ensure!(
            self.health_check_timeout_secs > 0,
            "health_check_timeout_secs must be > 0"
        );
        anyhow::ensure!(self.unhealthy_threshold >= 1, "unhealthy_threshold must be >= 1");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use figment::Jail;

    // Env vars are process-global, so config tests that touch them run inside
    // a `figment::Jail`, which serializes access across tests and restores
    // the environment afterward — avoids cross-test pollution under `cargo
    // test`'s default parallel execution.

    #[test]
    fn minimal_config_file_fills_in_defaults() {
        Jail::expect_with(|jail| {
            jail.create_file(
                "config.toml",
                r#"members_repo_url = "https://example.com/members.git""#,
            )?;

            let config = ServerConfig::load(Some(Path::new("config.toml"))).unwrap();
            assert_eq!(config.members_repo_url, "https://example.com/members.git");
            assert_eq!(config.ring_name, "My Webring");
            assert_eq!(config.sync_interval_secs, 300);
            assert_eq!(config.unhealthy_threshold, 3);
            Ok(())
        });
    }

    #[test]
    fn missing_repo_url_fails_validation() {
        Jail::expect_with(|jail| {
            jail.create_file("config.toml", r#"ring_name = "No Repo Set""#)?;

            let result = ServerConfig::load(Some(Path::new("config.toml")));
            assert!(result.is_err());
            Ok(())
        });
    }

    #[test]
    fn env_var_overrides_file_value() {
        Jail::expect_with(|jail| {
            jail.create_file(
                "config.toml",
                r#"
                    members_repo_url = "https://example.com/members.git"
                    ring_name = "From File"
                "#,
            )?;
            jail.set_env("WEBRING_RING_NAME", "From Env");

            let config = ServerConfig::load(Some(Path::new("config.toml"))).unwrap();
            assert_eq!(config.ring_name, "From Env");
            Ok(())
        });
    }
}

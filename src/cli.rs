use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Clone, Debug, Parser)]
#[command(
    name = "xpdelve",
    version,
    about = "A responsive explorer for Crossplane composite resources and their traces",
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Configuration file. Defaults to $XDG_CONFIG_HOME/xpdelve/config.toml,
    /// or ~/.config/xpdelve/config.toml.
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Kubernetes context used by Crossplane and native operations.
    #[arg(long, global = true)]
    pub context: Option<String>,

    /// Namespace passed to the Crossplane trace command.
    #[arg(short = 'n', long, global = true)]
    pub namespace: Option<String>,

    /// Kubeconfig used by Crossplane and native operations.
    #[arg(long, global = true)]
    pub kubeconfig: Option<PathBuf>,

    /// Legacy trace command prefix, parsed as shell words without a shell.
    #[arg(long, global = true)]
    pub cmd: Option<String>,

    /// Disable all mutating actions.
    #[arg(long, global = true)]
    pub readonly: bool,

    /// Do not check GitHub for a newer xpdelve release.
    #[arg(long, global = true)]
    pub no_update_check: bool,

    /// Use the compact column set.
    #[arg(long, global = true)]
    pub short: bool,

    /// Start with automatic refresh of the overview and of traces disabled.
    #[arg(long, global = true)]
    pub no_watch: bool,

    /// Trace refresh interval in whole seconds, at least 1 (for example 5 or 5s).
    /// The overview refreshes every 30 seconds.
    #[arg(long, value_parser = parse_duration, global = true)]
    pub trace_interval: Option<Duration>,

    /// Limit the overview to these API groups and their subgroups. Repeat the flag
    /// or separate groups with commas. Use * for no limit.
    #[arg(long, value_name = "API-GROUP", value_delimiter = ',', global = true)]
    pub scope: Vec<String>,

    #[command(subcommand)]
    pub command: Option<Command>,

    /// Root resource as Kind/name or as separate Kind name arguments. Omit it on a
    /// terminal to open the overview of every composite resource.
    #[arg(value_name = "RESOURCE", num_args = 0..=2)]
    pub resource: Vec<String>,
}

#[derive(Clone, Debug, Subcommand)]
pub enum Command {
    /// Print version information.
    Version,
    /// Print build and runtime diagnostics.
    Info,
    /// Replace this binary with the latest GitHub release.
    SelfUpdate {
        /// Only report whether a newer release exists.
        #[arg(long, conflicts_with = "to")]
        check: bool,
        /// Install this version instead of the latest, newer or older.
        #[arg(long, value_name = "VERSION")]
        to: Option<String>,
    },
    /// Generate shell completion.
    Completion {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Elvish,
    Fish,
    Powershell,
    Zsh,
}

impl From<Shell> for clap_complete::Shell {
    fn from(value: Shell) -> Self {
        match value {
            Shell::Bash => Self::Bash,
            Shell::Elvish => Self::Elvish,
            Shell::Fish => Self::Fish,
            Shell::Powershell => Self::PowerShell,
            Shell::Zsh => Self::Zsh,
        }
    }
}

impl Cli {
    pub fn root_resource(&self) -> Result<Option<String>> {
        if !self.scope.is_empty() && (self.command.is_some() || !self.resource.is_empty()) {
            bail!("--scope only applies when no resource is given");
        }
        if self.command.is_some() {
            if !self.resource.is_empty() {
                bail!("a resource cannot be used with a utility command");
            }
            return Ok(None);
        }

        match self.resource.as_slice() {
            [] => Ok(None),
            [qualified] if valid_qualified_resource(qualified) => Ok(Some(qualified.clone())),
            [kind, name] if valid_part(kind) && valid_part(name) => {
                Ok(Some(format!("{kind}/{name}")))
            }
            [_] => bail!("resource must use Kind/name syntax"),
            _ => bail!("resource must use Kind/name or Kind name syntax"),
        }
    }
}

fn valid_qualified_resource(value: &str) -> bool {
    let mut parts = value.split('/');
    matches!((parts.next(), parts.next(), parts.next()), (Some(kind), Some(name), None) if valid_part(kind) && valid_part(name))
}

fn valid_part(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains('/') && !value.chars().any(char::is_whitespace)
}

fn parse_duration(value: &str) -> Result<Duration, String> {
    let value = value.trim();
    let seconds = value
        .strip_suffix('s')
        .unwrap_or(value)
        .parse::<u64>()
        .map_err(|_| "expected whole seconds, for example 5 or 5s".to_string())?;
    if seconds < 1 {
        return Err("must be at least 1 second".to_string());
    }
    Ok(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_interval_takes_whole_seconds_of_at_least_one() {
        assert_eq!(parse_duration("5"), Ok(Duration::from_secs(5)));
        assert_eq!(parse_duration("5s"), Ok(Duration::from_secs(5)));
        assert!(parse_duration("0").unwrap_err().contains("at least 1"));
        assert!(parse_duration("2.5").unwrap_err().contains("whole seconds"));
    }

    #[test]
    fn accepts_both_resource_forms() {
        let slash = Cli::try_parse_from(["xpdelve", "Bucket/example"]).unwrap();
        assert_eq!(
            slash.root_resource().unwrap().as_deref(),
            Some("Bucket/example")
        );

        let separate = Cli::try_parse_from(["xpdelve", "Bucket", "example"]).unwrap();
        assert_eq!(
            separate.root_resource().unwrap().as_deref(),
            Some("Bucket/example")
        );
    }

    #[test]
    fn rejects_incomplete_resource() {
        let cli = Cli::try_parse_from(["xpdelve", "Bucket"]).unwrap();
        assert!(cli.root_resource().is_err());
    }

    #[test]
    fn scope_accepts_repeats_commas_and_an_empty_value() {
        let cli =
            Cli::try_parse_from(["xpdelve", "--scope", "a.io,b.io", "--scope", "c.io"]).unwrap();
        assert_eq!(cli.scope, ["a.io", "b.io", "c.io"]);
        assert_eq!(cli.root_resource().unwrap(), None);
        let empty = Cli::try_parse_from(["xpdelve", "--scope="]).unwrap();
        assert_eq!(
            crate::overview::Scope::parse(&empty.scope).unwrap(),
            Default::default()
        );
    }

    #[test]
    fn self_update_takes_check_or_a_version() {
        let cli = Cli::try_parse_from(["xpdelve", "self-update", "--to", "1.2.3"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::SelfUpdate { check: false, to: Some(version) }) if version == "1.2.3"
        ));
        assert!(
            Cli::try_parse_from(["xpdelve", "self-update", "--check", "--to", "1.2.3"]).is_err()
        );
    }

    #[test]
    fn scope_conflicts_with_a_resource_or_utility_command() {
        let with_resource =
            Cli::try_parse_from(["xpdelve", "--scope", "a.io", "Bucket/x"]).unwrap();
        let error = with_resource.root_resource().unwrap_err().to_string();
        assert!(error.contains("--scope only applies when no resource is given"));

        let with_command = Cli::try_parse_from(["xpdelve", "--scope", "a.io", "info"]).unwrap();
        assert!(with_command.root_resource().is_err());
    }
}

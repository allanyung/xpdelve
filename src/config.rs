use std::collections::{BTreeMap, HashMap};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::cli::Cli;
use crate::overview::Scope;

const DEFAULT_STDOUT_LIMIT: usize = 256 * 1024 * 1024;
const DEFAULT_STDERR_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub read_only: bool,
    pub update_check: bool,
    pub trace: TraceConfig,
    pub ui: UiConfig,
    pub overview: OverviewConfig,
    pub skin: SkinConfig,
    pub extra_columns: BTreeMap<String, Vec<ExtraColumnConfig>>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExtraColumnConfig {
    pub name: String,
    pub path: String,
    pub width: Option<usize>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TraceConfig {
    pub program: String,
    pub args: Vec<String>,
    pub resource_args: Vec<String>,
    pub context_args: Vec<String>,
    pub namespace_args: Vec<String>,
    pub interval_seconds: u64,
    pub timeout_seconds: Option<u64>,
    pub stdout_limit_bytes: usize,
    pub stderr_limit_bytes: usize,
    pub retry_backoff_max_seconds: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OverviewConfig {
    /// API groups, and their subgroups, whose roots the overview shows.
    pub scope: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    pub color: ColorMode,
    pub ascii: bool,
    pub short: bool,
    pub show_logical_name: bool,
    pub show_external_name: bool,
    pub show_management_policies: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkinConfig {
    pub name: Option<String>,
    pub colors: HashMap<String, String>,
    /// Paint the skin's background on the main screen and full-screen views.
    /// Off by default so transparent terminals keep their own background.
    pub background: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorMode {
    #[default]
    Auto,
    Always,
    Never,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: 1,
            read_only: false,
            update_check: true,
            trace: TraceConfig::default(),
            ui: UiConfig::default(),
            overview: OverviewConfig::default(),
            skin: SkinConfig::default(),
            extra_columns: BTreeMap::new(),
        }
    }
}

impl Default for TraceConfig {
    fn default() -> Self {
        Self {
            program: "crossplane".into(),
            args: vec![
                "resource".into(),
                "trace".into(),
                "-o".into(),
                "json".into(),
            ],
            resource_args: vec!["{resource}".into()],
            context_args: vec!["--context".into(), "{context}".into()],
            namespace_args: vec!["--namespace".into(), "{namespace}".into()],
            interval_seconds: 5,
            timeout_seconds: None,
            stdout_limit_bytes: DEFAULT_STDOUT_LIMIT,
            stderr_limit_bytes: DEFAULT_STDERR_LIMIT,
            retry_backoff_max_seconds: 60,
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            color: ColorMode::Auto,
            ascii: false,
            short: false,
            show_logical_name: false,
            show_external_name: false,
            show_management_policies: false,
        }
    }
}

impl Config {
    pub fn load(cli: &Cli) -> Result<Self> {
        Self::load_from(cli, &cli.config.clone().unwrap_or_else(default_path))
    }

    /// `path` must be the explicit `--config` value when one was given, else the default path.
    pub fn load_from(cli: &Cli, path: &Path) -> Result<Self> {
        let mut config = if path.exists() {
            let source = fs::read_to_string(path)
                .with_context(|| format!("failed to read configuration {}", path.display()))?;
            toml::from_str::<Self>(&source)
                .with_context(|| format!("invalid configuration {}", path.display()))?
        } else if cli.config.is_some() {
            bail!("configuration file does not exist: {}", path.display());
        } else {
            Self::default()
        };

        Scope::parse(&config.overview.scope)
            .with_context(|| format!("invalid [overview] scope in {}", path.display()))?;
        config.validate()?;
        config.apply_cli(cli)?;
        config.validate()?;
        Ok(config)
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.trace.interval_seconds)
    }

    pub fn timeout(&self) -> Option<Duration> {
        self.trace.timeout_seconds.map(Duration::from_secs)
    }

    /// The scope the overview starts with, after CLI overrides. `validate` has already
    /// accepted the entries.
    pub fn overview_scope(&self) -> Scope {
        Scope::parse(&self.overview.scope).unwrap_or_default()
    }

    fn apply_cli(&mut self, cli: &Cli) -> Result<()> {
        if let Some(command) = &cli.cmd {
            let mut words = shell_words::split(command).context("invalid --cmd shell words")?;
            if words.is_empty() {
                bail!("--cmd cannot be empty");
            }
            self.trace.program = words.remove(0);
            self.trace.args = words;
        }
        if cli.readonly {
            self.read_only = true;
        }
        if cli.no_update_check {
            self.update_check = false;
        }
        if cli.short {
            self.ui.short = true;
        }
        if let Some(interval) = cli.watch_interval {
            self.trace.interval_seconds = interval.as_secs();
        }
        if !cli.scope.is_empty() {
            Scope::parse(&cli.scope).context("invalid --scope")?;
            self.overview.scope = cli.scope.clone();
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != 1 {
            bail!(
                "unsupported configuration schema version {}",
                self.schema_version
            );
        }
        if self.trace.program.trim().is_empty() {
            bail!("trace.program cannot be empty");
        }
        if self.trace.interval_seconds < 1 {
            bail!("trace.interval_seconds must be at least 1");
        }
        if self.trace.stdout_limit_bytes == 0 || self.trace.stderr_limit_bytes == 0 {
            bail!("trace output limits must be greater than zero");
        }
        if self.trace.retry_backoff_max_seconds == 0 {
            bail!("trace.retry_backoff_max_seconds must be at least 1");
        }
        validate_placeholder(&self.trace.resource_args, "{resource}", true)?;
        validate_placeholder(&self.trace.context_args, "{context}", false)?;
        validate_placeholder(&self.trace.namespace_args, "{namespace}", false)?;
        Scope::parse(&self.overview.scope).context("invalid [overview] scope")?;
        crate::theme::validate_skin(&self.skin)?;
        crate::columns::validate(&self.extra_columns)?;
        Ok(())
    }
}

fn validate_placeholder(args: &[String], placeholder: &str, required: bool) -> Result<()> {
    let count = args
        .iter()
        .filter(|arg| arg.as_str() == placeholder)
        .count();
    if required && count != 1 {
        bail!("trace.resource_args must contain {placeholder} exactly once");
    }
    if !required && !args.is_empty() && count != 1 {
        bail!("non-empty trace arguments must contain {placeholder} exactly once");
    }
    Ok(())
}

/// `$XDG_CONFIG_HOME/xpdelve/config.toml`, else `~/.config/xpdelve/config.toml`.
pub fn default_path() -> PathBuf {
    config_path_from(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

/// `$XDG_STATE_HOME/xpdelve`, else `~/.local/state/xpdelve`.
pub fn state_dir() -> PathBuf {
    state_dir_from(env::var_os("XDG_STATE_HOME"), env::var_os("HOME"))
}

fn config_path_from(xdg: Option<OsString>, home: Option<OsString>) -> PathBuf {
    xpdelve_dir(xdg, home, ".config").join("config.toml")
}

fn state_dir_from(xdg: Option<OsString>, home: Option<OsString>) -> PathBuf {
    xpdelve_dir(xdg, home, ".local/state")
}

// An empty variable counts as unset. Without `HOME` the path is relative to
// the working directory.
fn xpdelve_dir(xdg: Option<OsString>, home: Option<OsString>, home_relative: &str) -> PathBuf {
    if let Some(xdg) = xdg.filter(|value| !value.is_empty()) {
        return PathBuf::from(xdg).join("xpdelve");
    }
    home.filter(|value| !value.is_empty())
        .map_or_else(|| Path::new(".").to_path_buf(), PathBuf::from)
        .join(home_relative)
        .join("xpdelve")
}

pub fn persist_skin(path: &Path, name: &str) -> Result<()> {
    crate::theme::validate_skin(&SkinConfig {
        name: Some(name.to_owned()),
        colors: HashMap::new(),
        background: false,
    })?;
    let source = if path.exists() {
        fs::read_to_string(path)
            .with_context(|| format!("failed to read configuration {}", path.display()))?
    } else {
        String::new()
    };
    let updated = update_skin_name(&source, name)?;
    toml::from_str::<Config>(&updated)
        .with_context(|| format!("updated configuration {} is invalid", path.display()))?;

    crate::atomicfile::write(path, &updated)
        .with_context(|| format!("failed to write configuration {}", path.display()))
}

fn update_skin_name(source: &str, name: &str) -> Result<String> {
    let mut document = source
        .parse::<DocumentMut>()
        .context("failed to parse configuration")?;
    let skin = document
        .as_table_mut()
        .entry("skin")
        .or_insert_with(|| Item::Table(Table::new()));
    if let Item::Table(table) = skin
        && !table.is_dotted()
    {
        table.set_implicit(false);
    }
    let skin = skin
        .as_table_like_mut()
        .context("`skin` in the configuration is not a table")?;
    match skin.get_mut("name") {
        Some(Item::Value(previous)) => {
            let mut updated = Value::from(name);
            *updated.decor_mut() = previous.decor().clone();
            *previous = updated;
        }
        _ => {
            skin.insert("name", Item::Value(Value::from(name)));
        }
    }
    Ok(document.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(value: &str) -> Option<OsString> {
        Some(value.into())
    }

    #[test]
    fn config_and_state_prefer_xdg_then_home_then_working_directory() {
        assert_eq!(
            config_path_from(os("/x/config"), os("/home/u")),
            Path::new("/x/config/xpdelve/config.toml")
        );
        assert_eq!(
            state_dir_from(os("/x/state"), os("/home/u")),
            Path::new("/x/state/xpdelve")
        );
        assert_eq!(
            config_path_from(None, os("/home/u")),
            Path::new("/home/u/.config/xpdelve/config.toml")
        );
        assert_eq!(
            state_dir_from(None, os("/home/u")),
            Path::new("/home/u/.local/state/xpdelve")
        );
        assert_eq!(
            config_path_from(os(""), os("/home/u")),
            Path::new("/home/u/.config/xpdelve/config.toml")
        );
        assert_eq!(
            state_dir_from(os(""), os("")),
            Path::new("./.local/state/xpdelve")
        );
        assert_eq!(
            config_path_from(None, None),
            Path::new("./.config/xpdelve/config.toml")
        );
    }

    #[test]
    fn update_check_defaults_on_and_the_flag_turns_it_off() {
        use clap::Parser;

        assert!(Config::default().update_check);
        let config: Config = toml::from_str("update_check = false").unwrap();
        assert!(!config.update_check);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "update_check = true\n").unwrap();
        let cli = Cli::parse_from([
            "xpdelve",
            "--config",
            path.to_str().unwrap(),
            "--no-update-check",
            "Root/root",
        ]);
        assert!(!Config::load(&cli).unwrap().update_check);
    }

    #[test]
    fn overview_scope_defaults_to_unlimited_and_loads_from_toml() {
        assert!(Config::default().overview_scope().is_unlimited());
        let config: Config =
            toml::from_str("[overview]\nscope = ['a.io', 'B.example.org']").unwrap();
        config.validate().unwrap();
        assert_eq!(config.overview_scope().groups, ["a.io", "b.example.org"]);
        assert!(toml::from_str::<Config>("[overview]\nunknown = 1").is_err());
    }

    #[test]
    fn the_cli_scope_replaces_the_configured_one_and_star_clears_it() {
        use clap::Parser;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[overview]\nscope = ['a.io']\n").unwrap();
        let config_arg = path.to_str().unwrap();
        let load = |extra: &[&str]| {
            let mut args = vec!["xpdelve", "--config", config_arg];
            args.extend(extra);
            Config::load(&Cli::parse_from(args))
                .unwrap()
                .overview_scope()
        };
        assert_eq!(load(&[]).groups, ["a.io"]);
        assert_eq!(load(&["--scope", "b.io"]).groups, ["b.io"]);
        assert!(load(&["--scope", "*"]).is_unlimited());
        assert!(load(&["--scope="]).is_unlimited());
        let bad = Cli::parse_from(["xpdelve", "--config", config_arg, "--scope", "*.b.io"]);
        assert!(Config::load(&bad).is_err());
    }

    #[test]
    fn scope_errors_name_where_the_value_came_from() {
        use clap::Parser;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "[overview]\nscope = ['*.from.file']\n").unwrap();
        let config_arg = path.to_str().unwrap();
        let from_file =
            Config::load(&Cli::parse_from(["xpdelve", "--config", config_arg])).unwrap_err();
        assert_eq!(
            format!("{from_file:#}"),
            format!(
                "invalid [overview] scope in {}: entry \"*.from.file\" already matches subgroups; drop the \"*.\"",
                path.display()
            )
        );
        let good = directory.path().join("good.toml");
        fs::write(&good, "[overview]\nscope = ['a.io']\n").unwrap();
        let from_flag = Config::load(&Cli::parse_from([
            "xpdelve",
            "--config",
            good.to_str().unwrap(),
            "--scope",
            "*.x",
        ]))
        .unwrap_err();
        assert_eq!(
            format!("{from_flag:#}"),
            "invalid --scope: entry \"*.x\" already matches subgroups; drop the \"*.\""
        );
        let combined =
            Config::load(&Cli::parse_from(["xpdelve", "--scope", "*,a.io"])).unwrap_err();
        assert_eq!(
            format!("{combined:#}"),
            "invalid --scope: \"*\" means no limit and cannot be combined with other entries"
        );
    }

    #[test]
    fn rejects_invalid_overview_scope_entries() {
        for bad in [
            vec!["a b"],
            vec!["a/b"],
            vec!["*.example.org"],
            vec!["*io"],
            vec!["*", "a.io"],
            vec!["a.io", ""],
        ] {
            let mut config = Config::default();
            config.overview.scope = bad.iter().map(|entry| (*entry).to_owned()).collect();
            assert!(config.validate().is_err(), "{bad:?} should be rejected");
        }
        let mut config = Config::default();
        config.overview.scope = vec!["example.org".into(), "other.org".into()];
        config.validate().unwrap();
    }

    #[test]
    fn defaults_are_valid() {
        Config::default().validate().unwrap();
        assert!(!Config::default().ui.show_logical_name);
        assert!(!Config::default().ui.show_external_name);
        assert!(!Config::default().ui.show_management_policies);
    }

    #[test]
    fn column_visibility_settings_default_to_false_and_accept_only_booleans() {
        const SETTINGS: [&str; 3] = [
            "show_logical_name",
            "show_external_name",
            "show_management_policies",
        ];
        fn enabled(config: &Config) -> [bool; 3] {
            [
                config.ui.show_logical_name,
                config.ui.show_external_name,
                config.ui.show_management_policies,
            ]
        }

        for source in [
            "",
            "[ui]",
            "[ui]\nshort = true",
            "[ui]\nshow_logical_name = false\nshow_external_name = false",
            "[ui]\nshow_management_policies = false",
        ] {
            let config: Config = toml::from_str(source).unwrap();
            assert_eq!(enabled(&config), [false; 3], "{source}");
        }
        for (index, setting) in SETTINGS.into_iter().enumerate() {
            let config: Config = toml::from_str(&format!("[ui]\n{setting} = true")).unwrap();
            let mut expected = [false; 3];
            expected[index] = true;
            assert_eq!(enabled(&config), expected, "{setting}");
            for value in ["'false'", "0", "[]"] {
                assert!(
                    toml::from_str::<Config>(&format!("[ui]\n{setting} = {value}")).is_err(),
                    "{setting} = {value}"
                );
            }
        }
    }

    #[test]
    fn loads_extra_columns_and_rejects_invalid_configuration() {
        use clap::Parser;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let cli = Cli::parse_from(["xpdelve", "--config", path.to_str().unwrap(), "Root/root"]);
        fs::write(
            &path,
            "[[extra_columns.\"Widget.example.org\"]]\nname='VALUE'\npath='/status/value'",
        )
        .unwrap();
        let config = Config::load(&cli).unwrap();
        assert_eq!(config.schema_version, 1);
        let column = &config.extra_columns["Widget.example.org"][0];
        assert_eq!(column.name, "VALUE");
        assert_eq!(column.path, "/status/value");
        assert_eq!(column.width, None);

        fs::write(
            &path,
            "[[extra_columns.\"Widget.example.org\"]]\nname='VALUE'\npath='status.value'",
        )
        .unwrap();
        let error = Config::load(&cli).unwrap_err().to_string();
        assert!(error.contains("extra_columns.Widget.example.org"));
        assert!(error.contains("JSON Pointer"));
    }

    #[test]
    fn skin_updates_preserve_extra_column_arrays() {
        let source = "# keep columns\n[[extra_columns.Secret]]\nname='OWNER'\npath='/metadata/name'\n[[extra_columns.Secret]]\nname='NAMESPACE'\npath='/metadata/namespace'\nwidth=20\n";
        let updated = update_skin_name(source, "nord").unwrap();
        assert!(updated.starts_with(source));
        let config: Config = toml::from_str(&updated).unwrap();
        config.validate().unwrap();
        assert_eq!(config.extra_columns["Secret"].len(), 2);
        assert_eq!(config.extra_columns["Secret"][1].width, Some(20));
        assert_eq!(config.skin.name.as_deref(), Some("nord"));
    }

    #[test]
    fn rejects_unknown_fields() {
        let error = toml::from_str::<Config>("schema_version = 1\nunknown = true").unwrap_err();
        assert!(error.to_string().contains("unknown"));
    }

    #[test]
    fn rejects_unknown_ui_fields() {
        let error = toml::from_str::<Config>("[ui]\nunknown = true").unwrap_err();
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn accepts_valid_skin_and_rejects_invalid_skin() {
        let valid = toml::from_str::<Config>(
            "schema_version = 1\n[skin]\nname = 'gruvbox-dark'\n[skin.colors]\nred = '#fb4934'",
        )
        .unwrap();
        valid.validate().unwrap();

        let invalid =
            toml::from_str::<Config>("schema_version = 1\n[skin]\nname = 'missing'").unwrap();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn updates_skin_without_discarding_other_configuration() {
        let source = "# keep me\nread_only = true\n\n[skin]\n# skin comment\nname = 'nord' # choice\n\n[skin.colors]\nred = '#ff0000'\n";
        let updated = update_skin_name(source, "dracula").unwrap();
        assert!(updated.contains("# keep me"));
        assert!(updated.contains("name = \"dracula\" # choice"));
        assert!(updated.contains("red = '#ff0000'"));
        let config: Config = toml::from_str(&updated).unwrap();
        assert_eq!(config.skin.name.as_deref(), Some("dracula"));
    }

    #[test]
    fn adds_skin_before_an_existing_colors_table() {
        let source = "[skin.colors]\nred = '#ff0000'\n";
        let updated = update_skin_name(source, "nord").unwrap();
        let config: Config = toml::from_str(&updated).unwrap();
        assert_eq!(config.skin.name.as_deref(), Some("nord"));
        assert_eq!(
            config.skin.colors.get("red").map(String::as_str),
            Some("#ff0000")
        );
    }

    #[test]
    fn skin_update_keeps_comments_order_and_unrelated_keys() {
        let source = "# top\nread_only = true\n\n[ui]\n# ui note\nsomething = 1 # trailing\n\n[skin]\n# skin comment\nname = 'nord' # choice\n\n[trace]\nx = 2\n";
        let updated = update_skin_name(source, "dracula").unwrap();
        assert_eq!(
            updated,
            source.replace("name = 'nord'", "name = \"dracula\"")
        );
    }

    #[test]
    fn skin_update_does_not_treat_a_hash_in_a_quoted_value_as_a_comment() {
        let source = "title = \"a # b\"\n\n[skin]\nname = \"x # y\" # real comment\n";
        let updated = update_skin_name(source, "nord").unwrap();
        assert!(updated.contains("title = \"a # b\""));
        assert!(updated.contains("name = \"nord\" # real comment"));
        let document: toml::Table = toml::from_str(&updated).unwrap();
        assert_eq!(document["skin"]["name"].as_str(), Some("nord"));
        assert_eq!(document["title"].as_str(), Some("a # b"));
    }

    #[test]
    fn skin_update_handles_empty_source_and_a_missing_table() {
        assert_eq!(
            update_skin_name("", "nord").unwrap(),
            "[skin]\nname = \"nord\"\n"
        );
        let updated = update_skin_name("read_only = true\n", "nord").unwrap();
        assert!(updated.starts_with("read_only = true\n"));
        let config: Config = toml::from_str(&updated).unwrap();
        assert!(config.read_only);
        assert_eq!(config.skin.name.as_deref(), Some("nord"));
    }

    #[test]
    fn skin_update_adds_a_name_to_an_existing_skin_table() {
        let source = "[skin]\nbackground = true\n";
        let updated = update_skin_name(source, "nord").unwrap();
        let config: Config = toml::from_str(&updated).unwrap();
        assert!(config.skin.background);
        assert_eq!(config.skin.name.as_deref(), Some("nord"));
    }

    #[test]
    fn skin_update_replaces_a_dotted_name() {
        let updated =
            update_skin_name("skin.name = 'nord'\nread_only = true\n", "dracula").unwrap();
        assert_eq!(updated, "skin.name = \"dracula\"\nread_only = true\n");
    }

    #[test]
    fn skin_update_rejects_invalid_toml_and_a_non_table_skin() {
        assert!(update_skin_name("this is = = bad", "nord").is_err());
        assert!(update_skin_name("skin = 'nord'\n", "nord").is_err());
    }
}

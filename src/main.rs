use std::io::{self, IsTerminal};

use anyhow::{Context, Result};
use clap::{CommandFactory, Parser};
use clap_complete::generate;
use xpdelve::app::{self, Mode};
use xpdelve::cli::{Cli, Command};
use xpdelve::config::{self, Config};
use xpdelve::theme::Theme;
use xpdelve::trace;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    if cli.command.is_some() {
        cli.root_resource()?;
    }
    match cli.command {
        Some(Command::Version) => {
            print_version();
            return Ok(());
        }
        Some(Command::Info) => {
            print_info(&cli)?;
            return Ok(());
        }
        Some(Command::Completion { shell }) => {
            let mut command = Cli::command();
            let name = command.get_name().to_owned();
            let shell: clap_complete::Shell = shell.into();
            generate(shell, &mut command, name, &mut io::stdout());
            return Ok(());
        }
        None => {}
    }

    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let Some(mode) = Mode::select(cli.root_resource()?, interactive) else {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    };
    let path = cli.config.clone().unwrap_or_else(config::default_path);
    let config = Config::load_from(&cli, &path)?;
    app::run(&cli, mode, config, path).await
}

fn print_version() {
    println!("app: xpdelve");
    println!("version: {}", env!("CARGO_PKG_VERSION"));
}

fn print_info(cli: &Cli) -> Result<()> {
    let path = cli.config.clone().unwrap_or_else(config::default_path);
    let config = Config::load_from(cli, &path).context("configuration check failed")?;
    print_version();
    println!("config: {}", path.display());
    println!("trace program: {}", config.trace.program);
    println!(
        "trace program available: {}",
        trace::executable_available(&config.trace.program).unwrap_or(false)
    );
    println!("read only: {}", config.read_only);
    println!("update check: {}", config.update_check);
    println!("state directory: {}", config::state_dir().display());
    match xpdelve::update::cached(&xpdelve::update::cache_path()) {
        Some(release) => println!("latest known release: v{}", release.version),
        None => println!("latest known release: unknown"),
    }
    println!(
        "configured skin: {}",
        config.skin.name.as_deref().unwrap_or("auto")
    );
    let theme = Theme::resolve(&config.skin, config.ui.color)?;
    println!("resolved skin: {}", theme.resolved_name);
    println!("colors enabled: {}", theme.colors_enabled);
    println!("platform: {}", std::env::consts::OS);
    println!("architecture: {}", std::env::consts::ARCH);
    Ok(())
}

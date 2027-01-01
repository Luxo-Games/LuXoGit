//! Use the setup code compiled into this build, even after an in-app update.
//! Never execute a setup file from the checkout or a user-selected folder.
#[cfg(not(target_os = "macos"))]
use std::env;
#[cfg(any(windows, target_os = "linux"))]
use std::process::{Command, Stdio};
use std::{
    io,
    path::{Path, PathBuf},
    process::Output,
};

#[derive(Debug)]
pub(super) struct Report {
    pub core: bool,
    pub accounts: bool,
    pub difftastic: io::Result<PathBuf>,
    pub details: String,
    pub proposal: Option<String>,
    #[cfg(any(target_os = "macos", test))]
    pub mac_help: Option<(&'static str, &'static str)>,
}

#[cfg(any(test, not(target_os = "macos")))]
impl Report {
    fn from_check(
        core: bool,
        success: bool,
        stdout: &[u8],
        difftastic: io::Result<PathBuf>,
    ) -> Self {
        let output = String::from_utf8_lossy(stdout);
        let mut proposals = Vec::new();
        let mut lines = Vec::new();
        if !success {
            for line in output.lines().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(command) = line.strip_prefix("Proposed command: ") {
                    // For display only. The installer recomputes its own fixed arguments.
                    proposals.push(command);
                } else if !line.starts_with("git version ")
                    && !line.starts_with("Run .")
                    && !line.starts_with("Checking optional")
                    && !line.starts_with("Some checks still")
                    && !line.starts_with("Keep your Secret Service")
                    && !line.starts_with(|c: char| c.is_ascii_digit())
                {
                    lines.push(line);
                }
            }
            if lines.is_empty() && proposals.is_empty() {
                lines.push(
                    "The check could not finish. Run setup from the extracted folder for details.",
                );
            }
        }
        Self {
            core,
            accounts: core && success,
            difftastic,
            details: lines.join("\n"),
            proposal: (!proposals.is_empty()).then(|| proposals.join("\n")),
            #[cfg(test)]
            mac_help: None,
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn check() -> io::Result<Report> {
    let tools = luxogit_core::dependency::macos::check();
    Ok(mac_report(
        tools.git,
        tools.description,
        tools.https,
        tools.manager,
        luxogit_core::structural::check_difftastic(),
    ))
}

#[cfg(any(target_os = "macos", test))]
fn mac_report(
    git: bool,
    description: String,
    https: bool,
    manager: bool,
    difftastic: io::Result<PathBuf>,
) -> Report {
    let mut details = vec![description];
    if !git {
        details.push("Install Git 2.45 or newer with Homebrew (brew install git) or update Apple's Command Line Tools. Then choose Check again.".into());
    }
    details.push(if https {
        "HTTPS curl is available.".into()
    } else {
        "Check /usr/bin/curl for HTTPS support.".into()
    });
    // Missing HTTPS support alone should never suggest reinstalling GCM.
    // Its probe needs Git, so wait for that check before offering help.
    let mac_help = if !git {
        Some(("Git installation guide", "https://git-scm.com/install/mac"))
    } else if !manager {
        details.push("Install Git Credential Manager for optional sign-in with Keychain.".into());
        Some((
            "Git Credential Manager for macOS",
            "https://github.com/git-ecosystem/git-credential-manager/blob/main/docs/install.md#macos",
        ))
    } else {
        details.push("Git Credential Manager is available.".into());
        None
    };
    Report {
        core: git,
        accounts: git && https && manager,
        difftastic,
        details: details.join("\n"),
        proposal: None,
        mac_help,
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn check() -> io::Result<Report> {
    let exe = env::current_exe()?;
    let difftastic = luxogit_core::structural::check_difftastic();
    let basic = run(&exe, &["--check"])?;
    if !basic.status.success() {
        return Ok(Report::from_check(false, false, &basic.stdout, difftastic));
    }
    let optional = run(&exe, &["--check", "--accounts"])?;
    Ok(Report::from_check(
        true,
        optional.status.success(),
        &optional.stdout,
        difftastic,
    ))
}

#[cfg(windows)]
fn difftastic_command() -> io::Result<Command> {
    use std::os::windows::process::CommandExt;
    let system = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| io::Error::other("Missing Windows system directory."))?
        .join("System32");
    let shell = system.join(r"WindowsPowerShell\v1.0");
    let mut command = Command::new(shell.join("powershell.exe"));
    // Embed the same pinned installer as the standalone Windows tool. Only
    // constant script text goes to PowerShell, never paths from the UI.
    command
        .current_dir(system)
        // A PowerShell 7 parent can pass incompatible module search paths to 5.1.
        .env("PSModulePath", shell.join("Modules"))
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(include_str!("../../../tools/install-difftastic.ps1"))
        .creation_flags(0x08000000)
        .stdin(Stdio::null());
    Ok(command)
}

#[cfg(any(windows, target_os = "linux"))]
pub(super) fn install_difftastic() -> io::Result<PathBuf> {
    use luxogit_core::structural::check_difftastic;
    // A PATH tool may have appeared since the dialog opened.
    match check_difftastic() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        result => return result,
    }
    #[cfg(windows)]
    let output = difftastic_command()?.output()?;
    #[cfg(target_os = "linux")]
    let output = run(&env::current_exe()?, &["--install", "--difftastic"])?;
    if !output.status.success() {
        return Err(io::Error::other(
            "Couldn’t install Difftastic. Check your connection to GitHub and write access to the tools folder, or use Difftastic releases.",
        ));
    }
    check_difftastic()
}

pub(super) fn shortcut(exe: &Path) -> io::Result<()> {
    let output = run(exe, &["--shortcut"])?;
    if output.status.success() {
        return Ok(());
    }
    let message = if output.stderr.is_empty() {
        output.stdout
    } else {
        output.stderr
    };
    let message = String::from_utf8_lossy(&message);
    Err(io::Error::other(
        message
            .lines()
            .next()
            .unwrap_or("Could not create the shortcut.")
            .to_owned(),
    ))
}

#[cfg(windows)]
fn command(dir: &Path, exe: &Path) -> io::Result<Command> {
    // Use a private, fixed filename. No user path is substituted into cmd syntax.
    let script = include_str!("../../../tools/setup.cmd")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .replace("%~dp0LuXoGit.exe", "%LUXOGIT_SETUP_TARGET%");
    std::fs::write(dir.join("setup.cmd"), script)?;
    let system = env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("Missing Windows system directory."))?;
    let mut cmd = Command::new(Path::new(&system).join("System32").join("cmd.exe"));
    cmd.current_dir(dir)
        .args(["/d", "/c", r".\setup.cmd"])
        .env("LUXOGIT_SETUP_TARGET", exe);
    Ok(cmd)
}

#[cfg(windows)]
fn run(exe: &Path, args: &[&str]) -> io::Result<Output> {
    use std::os::windows::process::CommandExt;
    let dir = tempfile::tempdir()?;
    command(dir.path(), exe)?
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .output()
}

#[cfg(windows)]
pub(super) fn install(_accounts: bool) -> io::Result<String> {
    use std::os::windows::process::CommandExt;
    let dir = tempfile::tempdir()?;
    // The setup script asks again in a visible console before starting WinGet.
    let status = command(dir.path(), &env::current_exe()?)?
        .arg("--install")
        .creation_flags(0x00000010)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "Installation was cancelled or failed. You can also use the Git for Windows installer.",
        ));
    }
    Ok("Restart LuXoGit after installation to pick up changes to PATH.".into())
}

#[cfg(target_os = "linux")]
fn script(shortcut: bool) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let script = include_str!("../../../tools/setup.sh").replace("\r\n", "\n");
    if shortcut {
        let cup = include_bytes!("../../../LuXoGit Design/Figures/LuXoGit cup.svg");
        script.replace(
            "cup_base64=\n",
            &format!("cup_base64={}\n", STANDARD.encode(cup)),
        )
    } else {
        script
    }
}

#[cfg(target_os = "linux")]
fn run(exe: &Path, args: &[&str]) -> io::Result<Output> {
    // Pass the executable as $0. setup.sh resolves its folder independently of cwd.
    Command::new("/bin/sh")
        .current_dir("/")
        .arg("-c")
        .arg(script(args == ["--shortcut"]))
        .arg(exe)
        .args(args)
        .stdin(Stdio::null())
        .output()
}

#[cfg(target_os = "linux")]
pub(super) fn install(accounts: bool) -> io::Result<String> {
    let exe = env::current_exe()?;
    // Keep sudo and the package manager in the user's terminal. No password
    // or package name is ever read from the UI or passed through LuXoGit.
    let script = format!(
        "(\n{}\n)\nprintf '\\nPress Enter to close. '\nread -r _",
        script(false)
    );
    for (terminal, flag) in [
        ("/usr/bin/x-terminal-emulator", "-e"),
        ("/usr/bin/konsole", "-e"),
        ("/usr/bin/gnome-terminal", "--"),
        ("/usr/bin/xfce4-terminal", "-x"),
        ("/usr/bin/kitty", "--"),
        ("/usr/bin/xterm", "-e"),
    ] {
        if !Path::new(terminal).is_file() {
            continue;
        }
        let mut cmd = Command::new(terminal);
        cmd.current_dir("/")
            .args([flag, "/bin/sh", "-c"])
            .arg(&script)
            .arg(&exe)
            .arg("--install");
        if accounts {
            cmd.arg("--accounts");
        }
        if let Ok(mut child) = cmd.spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(
                "Review the command in your terminal. When it finishes, choose Check again.".into(),
            );
        }
    }
    let extra = if accounts { " --accounts" } else { "" };
    Err(io::Error::other(format!(
        "Open a terminal in the extracted folder and run ./setup.sh --install{extra}."
    )))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn run(_: &Path, _: &[&str]) -> io::Result<Output> {
    Err(io::Error::other(
        "Automatic setup supports Windows and Linux.",
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn install(_: bool) -> io::Result<String> {
    Err(io::Error::other(
        "Automatic setup supports Windows and Linux.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_setup_offers_help_only_for_the_missing_dependency() {
        for (git, https, manager, help) in [
            (false, true, false, Some("Git installation guide")),
            (true, false, true, None),
            (true, true, false, Some("Git Credential Manager for macOS")),
            (true, false, false, Some("Git Credential Manager for macOS")),
            (true, true, true, None),
        ] {
            let report = mac_report(
                git,
                "Git probe result".into(),
                https,
                manager,
                Err(io::Error::other("Missing Difftastic")),
            );
            assert_eq!(report.core, git);
            assert_eq!(report.accounts, git && https && manager);
            assert!(report.difftastic.is_err() && report.proposal.is_none());
            assert_eq!(report.mac_help.map(|(label, _)| label), help);
            assert_eq!(report.details.contains("Check /usr/bin/curl"), !https);
            assert_eq!(
                report.details.contains("Install Git Credential Manager"),
                git && !manager
            );
            assert_eq!(
                report
                    .details
                    .contains("Git Credential Manager is available"),
                git && manager
            );
        }
    }

    #[test]
    fn distinguish_required_installs_from_optional_and_manual_fixes() {
        let missing = Report::from_check(false, false,
            b"Missing Git 2.45+\nProposed command: sudo apt-get --no-remove install git\nRun ./setup.sh --install\n", Ok("difft".into()));
        assert!(!missing.core && missing.difftastic.is_ok());
        assert_eq!(missing.details, "Missing Git 2.45+");
        assert_eq!(
            missing.proposal.unwrap(),
            "sudo apt-get --no-remove install git"
        );
        let optional = Report::from_check(true, false,
            b"git version 2.51.0\r\nChecking optional account sign-in\r\nMissing curl with HTTPS\r\n", Ok("difft".into()));
        assert!(optional.core && !optional.accounts);
        assert_eq!(optional.details, "Missing curl with HTTPS");
        assert!(optional.proposal.is_none());
        let both = Report::from_check(true, false,
            b"Proposed command: Download Git Credential Manager\nProposed command: sudo dnf install curl\n", Ok("difft".into()));
        assert_eq!(
            both.proposal.as_deref(),
            Some("Download Git Credential Manager\nsudo dnf install curl")
        );
        let ready = Report::from_check(
            true,
            true,
            b"git version 2.51.0",
            Err(io::Error::other("Missing Difftastic")),
        );
        assert!(ready.core && ready.difftastic.is_err());
        assert!(ready.accounts && ready.details.is_empty() && ready.proposal.is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "downloads the pinned release to a disposable Windows profile"]
    fn embedded_difftastic_installer_downloads_and_reuses_the_verified_tool() {
        let dir = tempfile::Builder::new()
            .prefix("Git & tools ")
            .tempdir()
            .unwrap();
        let exe = dir
            .path()
            .join("LuXoGit/tools/difftastic")
            .join(luxogit_core::structural::DIFFTASTIC_VERSION)
            .join("difft.exe");
        let install = || {
            difftastic_command()
                .unwrap()
                .env("LOCALAPPDATA", dir.path())
                .output()
                .unwrap()
        };
        let output = install();
        assert!(output.status.success(), "{output:?}");
        let version = Command::new(&exe).arg("--version").output().unwrap();
        assert!(version.status.success());
        assert!(
            String::from_utf8_lossy(&version.stdout).starts_with(&format!(
                "Difftastic {}",
                luxogit_core::structural::DIFFTASTIC_VERSION
            ))
        );
        let stamp = exe.metadata().unwrap().modified().unwrap();
        assert!(install().status.success());
        assert_eq!(exe.metadata().unwrap().modified().unwrap(), stamp);
        std::fs::write(&exe, "unexpected file").unwrap();
        assert!(!install().status.success());
        assert_eq!(std::fs::read(&exe).unwrap(), b"unexpected file");
    }

    #[cfg(windows)]
    #[test]
    fn missing_git_offers_winget_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        // Only where.exe can find this stand-in. No installer is needed.
        std::fs::write(dir.path().join("winget.exe"), []).unwrap();
        let system = Path::new(&env::var_os("SystemRoot").unwrap()).join("System32");
        let result = command(dir.path(), Path::new("unused.exe"))
            .unwrap()
            .env("PATH", env::join_paths([dir.path(), &system]).unwrap())
            .arg("--check")
            .output()
            .unwrap();
        assert!(!result.status.success());
        let report = Report::from_check(false, false, &result.stdout, Ok("difft".into()));
        assert!(report.details.contains("Git 2.45"), "{result:?}");
        assert_eq!(
            report.proposal.as_deref(),
            Some("winget install --id Git.Git --exact --source winget --interactive")
        );
    }

    #[cfg(windows)]
    #[test]
    fn embedded_windows_check_runs_from_private_folder_without_a_launcher() {
        let output = run(Path::new("missing.exe"), &["--check"]).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("git version"));
        assert!(
            !run(Path::new("missing.exe"), &["--shortcut"])
                .unwrap()
                .status
                .success()
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn embedded_linux_shortcut_uses_the_launcher_and_installs_its_icon() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let folder = tempfile::Builder::new()
            .prefix("Git & tools ")
            .tempdir()
            .unwrap();
        let exe = folder.path().join("luxogit");
        fs::write(&exe, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let data = folder.path().join("data");
        let run = |arg: &str| {
            Command::new("/bin/sh")
                .arg("-c")
                .arg(script(true))
                .arg(&exe)
                .arg(arg)
                .env("XDG_DATA_HOME", &data)
                .output()
                .unwrap()
        };
        run("--check");
        assert!(!data.exists());
        let output = run("--shortcut");
        assert!(output.status.success(), "{output:?}");
        let entry = fs::read_to_string(data.join("applications/luxogit.desktop")).unwrap();
        assert!(entry.contains(&format!("Exec=\"{}\"", exe.display())));
        assert!(
            data.join("icons/hicolor/scalable/apps/luxogit.svg")
                .is_file()
        );
    }
}

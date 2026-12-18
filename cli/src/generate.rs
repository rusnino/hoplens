//! `hoplens completions` and `hoplens man`: shell completion scripts and
//! manual pages, generated from the same definitions as `--help`, so they
//! never drift from the options. The release packages carry them
//! (`cli-release`, `cli-deb.sh`, the Homebrew formula); see docs/cli.md.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Command, CommandFactory};
use clap_complete::{Generator, Shell};
use clap_mangen::roff::{bold, italic, roman, Roff};
use clap_mangen::Man;

use crate::Cli;

#[derive(Args, Debug)]
pub struct CompletionsArgs {
    /// The shell: bash, zsh, fish, powershell or elvish.
    #[arg(required_unless_present = "dir")]
    pub shell: Option<Shell>,
    /// Write the scripts for every shell into this directory instead
    /// (hoplens.bash, _hoplens, hoplens.fish, _hoplens.ps1, hoplens.elv).
    #[arg(long, value_name = "DIR", conflicts_with = "shell", value_hint = clap::ValueHint::DirPath)]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct ManArgs {
    /// Write every page (hoplens.1 and hoplens-<command>.1) into this
    /// directory instead of hoplens(1) on stdout.
    #[arg(long, value_name = "DIR", value_hint = clap::ValueHint::DirPath)]
    pub dir: Option<PathBuf>,
}

const BIN: &str = "hoplens";

pub fn completions(args: &CompletionsArgs) -> anyhow::Result<ExitCode> {
    let mut cmd = Cli::command();
    if let Some(dir) = &args.dir {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::PowerShell,
            Shell::Elvish,
        ] {
            let path = dir.join(shell.file_name(BIN));
            let mut file = std::fs::File::create(&path)
                .with_context(|| format!("cannot write {}", path.display()))?;
            clap_complete::generate(shell, &mut cmd, BIN, &mut file);
        }
        return Ok(ExitCode::SUCCESS);
    }
    let shell = args.shell.expect("clap requires a shell without --dir");
    clap_complete::generate(shell, &mut cmd, BIN, &mut io::stdout().lock());
    Ok(ExitCode::SUCCESS)
}

pub fn man(args: &ManArgs) -> anyhow::Result<ExitCode> {
    let mut cmd = Cli::command().disable_help_subcommand(true);
    cmd.build();
    match &args.dir {
        None => io::stdout()
            .lock()
            .write_all(&page(&cmd, &main_sections())?)?,
        Some(dir) => {
            for path in write_pages(&cmd, dir)? {
                println!("{}", path.display());
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Every page into `dir`: hoplens.1, then hoplens-<command>.1.
fn write_pages(cmd: &Command, dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut written = Vec::new();
    let mut write = |name: String, bytes: Vec<u8>| -> anyhow::Result<()> {
        let path = dir.join(name);
        std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
        written.push(path);
        Ok(())
    };
    write(format!("{BIN}.1"), page(cmd, &main_sections())?)?;
    for sub in cmd.get_subcommands().filter(|s| !s.is_hide_set()) {
        let name = sub.get_display_name().unwrap_or(sub.get_name()).to_owned();
        write(format!("{name}.1"), page(sub, &sub_sections())?)?;
    }
    Ok(written)
}

/// The groff preamble every `Roff` render starts with (it defines the
/// apostrophe string): kept once, at the top of the page.
const PREAMBLE: &str = ".ie \\n(.g .ds Aq \\(aq\n.el .ds Aq '\n";

/// One page: clap's sections (name, synopsis, description, options,
/// commands), `extra` (exit status, examples, see also), then the version
/// (hoplens(1) only).
fn page(cmd: &Command, extra: &Roff) -> io::Result<Vec<u8>> {
    // The date too: without it the .TH line loses a field and man shows the
    // version where the date goes.
    let man = Man::new(cmd.clone())
        .date(page_date())
        .source(concat!("hoplens ", env!("CARGO_PKG_VERSION")))
        .manual("User Commands");
    let mut out = Vec::new();
    man.render_title(&mut out)?;
    let mut section = |render: &dyn Fn(&mut dyn Write) -> io::Result<()>| -> io::Result<()> {
        let mut buf = Vec::new();
        render(&mut buf)?;
        out.extend_from_slice(buf.strip_prefix(PREAMBLE.as_bytes()).unwrap_or(&buf));
        Ok(())
    };
    section(&|w| man.render_name_section(w))?;
    section(&|w| man.render_synopsis_section(w))?;
    section(&|w| man.render_description_section(w))?;
    section(&|w| man.render_options_section(w))?;
    if cmd.has_subcommands() {
        section(&|w| man.render_subcommands_section(w))?;
    }
    section(&|w| extra.to_writer(w))?;
    // Only hoplens itself has a version (clap_mangen would panic without).
    if cmd.get_version().is_some() {
        section(&|w| man.render_version_section(w))?;
    }
    Ok(out)
}

/// The pages' date, YYYY-MM-DD: $SOURCE_DATE_EPOCH when set (the release
/// packages are reproducible), otherwise today (UTC).
fn page_date() -> String {
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        });
    let (y, m, d) = civil(i64::try_from(secs / 86_400).unwrap_or(0));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Paragraphs and tagged entries for the extra sections.
fn heading(r: &mut Roff, title: &str) {
    r.control("SH", [title]);
}

fn entry(r: &mut Roff, tag: &str, text: &str) {
    r.control("TP", []).text([bold(tag)]).text([roman(text)]);
}

fn example(r: &mut Roff, command: &str, what: &str) {
    r.control("TP", [])
        .text([bold(command)])
        .text([roman(what)]);
}

/// hoplens(1): exit status, permissions, examples, see also, bugs.
fn main_sections() -> Roff {
    let mut r = Roff::new();
    heading(&mut r, "EXIT STATUS");
    entry(&mut r, "0", "Done.");
    entry(
        &mut r,
        "1",
        "The target never answered (ping, trace, mtu), no public address was found (myip), a layer failed (doctor), the TLS check found something (tls), a service failed (check) or no socket matched (sockets).",
    );
    entry(&mut r, "2", "An error; the message is on standard error.");
    entry(
        &mut r,
        "130",
        "Ctrl-C before trace finished its first round.",
    );

    heading(&mut r, "PERMISSIONS");
    r.text([roman(
        "No root and no setuid. ICMP goes through unprivileged datagram (\"ping\") sockets on Linux and macOS and through the IP Helper API on Windows; ports through plain connect(). Linux allows ping sockets only to the groups in ",
    ), bold("net.ipv4.ping_group_range"), roman("; where it is closed, hoplens says how to open it.")]);
    r.control("PP", []);
    r.text([
        bold("hoplens sockets"),
        roman(" shows what the system shows an ordinary user: on Linux every socket, but other users' processes unnamed; on macOS only the sockets of this user's processes; on Windows every socket and process. It says what it could not see; run it with sudo for the full picture. It never elevates itself."),
    ]);

    heading(&mut r, "EXAMPLES");
    example(&mut r, "hoplens doctor -r", "Check every layer, from the interfaces to a host, and print a Markdown report for a ticket.");
    example(
        &mut r,
        "hoplens doctor --compare ok.json",
        "What changed since a run saved with --save ok.json while the network worked.",
    );
    example(
        &mut r,
        "hoplens trace -c 20 one.one.one.one",
        "Traceroute report over 20 rounds, like mtr --report.",
    );
    example(
        &mut r,
        "hoplens mtu 8.8.8.8",
        "The largest packet that passes unfragmented, and who limits it.",
    );
    example(
        &mut r,
        "hoplens ping -c 5 -6 example.com",
        "Five Echo Requests over IPv6.",
    );
    example(
        &mut r,
        "hoplens tls mail.example.com:993",
        "The certificate, its trust and expiry; whether something intercepts TLS.",
    );
    example(
        &mut r,
        "hoplens tls smtp.example.com:587",
        "STARTTLS on a mail submission port, then the same check.",
    );
    example(
        &mut r,
        "hoplens tls ldap://dc1.corp.example.com",
        "A URL's scheme sets the port and STARTTLS: smtp, imap, ldap, postgres, mysql…",
    );
    example(
        &mut r,
        "hoplens check office.json",
        "A company's services from a profile: names, ports, certificates, the clock.",
    );
    example(
        &mut r,
        "hoplens sockets -l -p 5432",
        "Whether anything listens on port 5432, and which program.",
    );
    example(
        &mut r,
        "hoplens sockets 10.0.0.5",
        "Which programs talk to 10.0.0.5 (an address, a network such as 10.0.0.0/8, or a host name).",
    );
    example(
        &mut r,
        "hoplens dns example.com MX -s 9.9.9.9",
        "MX records from a chosen DNS server.",
    );
    example(
        &mut r,
        "hoplens ports -p 22,80,443 192.168.1.1",
        "TCP connect scan of three ports.",
    );
    example(
        &mut r,
        "hoplens --json trace example.com",
        "The same report as one JSON document, for scripts.",
    );

    heading(&mut r, "SEE ALSO");
    let mut refs: Vec<String> = Cli::command()
        .get_subcommands()
        .filter(|s| !s.is_hide_set() && s.get_name() != "help")
        .map(|s| format!("{BIN}-{}(1)", s.get_name()))
        .collect();
    refs.extend(
        [
            "ping(8)",
            "traceroute(8)",
            "mtr(8)",
            "dig(1)",
            "whois(1)",
            "ss(8)",
            "lsof(8)",
        ]
        .map(String::from),
    );
    r.text([roman(refs.join(", "))]);
    r.control("PP", []);
    r.text([
        roman("Documentation: "),
        italic("https://github.com/rusnino/hoplens/blob/main/docs/cli.md"),
    ]);

    heading(&mut r, "BUGS");
    r.text([
        roman("Report them at "),
        italic("https://github.com/rusnino/hoplens/issues"),
        roman("."),
    ]);
    r
}

/// hoplens-<command>(1): the exit status and options common to all are in
/// hoplens(1).
fn sub_sections() -> Roff {
    let mut r = Roff::new();
    heading(&mut r, "SEE ALSO");
    r.text([
        bold(BIN),
        roman("(1) for the exit status, permissions and examples; "),
        italic("https://github.com/rusnino/hoplens/blob/main/docs/cli.md"),
    ]);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Command {
        let mut cmd = Cli::command().disable_help_subcommand(true);
        cmd.build();
        cmd
    }

    #[test]
    fn every_shell_completes_the_commands_and_their_options() {
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::PowerShell,
            Shell::Elvish,
        ] {
            let mut out = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), BIN, &mut out);
            let text = String::from_utf8(out).unwrap();
            // Options without their dashes: fish writes `-l hide-addresses`.
            for word in [
                "doctor",
                "trace",
                "sockets",
                "completions",
                "hide-addresses",
                "max-hops",
            ] {
                assert!(text.contains(word), "{shell}: no {word}");
            }
        }
    }

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_439), (2025, 12, 17));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn the_main_page() {
        let text = String::from_utf8(page(&built(), &main_sections()).unwrap()).unwrap();
        assert!(text.starts_with(PREAMBLE), "{text}");
        assert_eq!(text.matches(".ds Aq").count(), 2, "one preamble");
        // Title, section, date, source, manual: five fields.
        let th = text.lines().find(|l| l.starts_with(".TH ")).unwrap();
        assert!(
            th.starts_with(".TH hoplens 1 20") && th.ends_with(" \"User Commands\""),
            "{th}"
        );
        for section in [
            "NAME",
            "SYNOPSIS",
            "OPTIONS",
            "SUBCOMMANDS",
            "EXIT STATUS",
            "EXAMPLES",
            "SEE ALSO",
            "BUGS",
            "VERSION",
        ] {
            assert!(
                text.contains(&format!(".SH {section}"))
                    || text.contains(&format!(".SH \"{section}\"")),
                "no {section}"
            );
        }
        assert!(text.contains("hoplens\\-doctor(1)"), "{text}");
    }

    #[test]
    fn a_page_per_command() {
        let dir = std::env::temp_dir().join(format!("hoplens-man-{}", std::process::id()));
        let written = write_pages(&built(), &dir).unwrap();
        let names: Vec<String> = written
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names[0], "hoplens.1");
        for name in ["hoplens-ping.1", "hoplens-doctor.1", "hoplens-man.1"] {
            assert!(names.iter().any(|n| n == name), "{names:?}");
        }
        assert!(!names.iter().any(|n| n.contains("help")), "{names:?}");
        let ping = std::fs::read_to_string(dir.join("hoplens-ping.1")).unwrap();
        assert!(
            ping.contains(".TH hoplens-ping 1 20")
                && ping.contains(concat!("\"hoplens ", env!("CARGO_PKG_VERSION"), "\"")),
            "{ping}"
        );
        // Global options reach every command's page.
        assert!(ping.contains("\\-\\-json"), "{ping}");
        // Every flag has a long form: clap_mangen writes a short-only flag
        // as "[\-4 ]" in the synopsis.
        assert!(!ping.contains(" ]"), "{ping}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

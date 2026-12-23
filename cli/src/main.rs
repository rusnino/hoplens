//! `hoplens`: the HopLens network diagnostics on the command line, over the
//! same Rust core as the app (`core/`). Every command is a thin adapter: the
//! networking lives in the core crates. See docs/cli.md.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod baseline;
mod check;
mod doctor;
mod errors;
mod generate;
mod hops;
mod hosts;
mod interrupt;
mod lan;
mod lookups;
mod mcp;
mod mtu;
mod netinfo;
mod ping;
mod ports;
mod sockets;
mod target;
mod text;
mod tls;
mod trace;
mod wake;

#[derive(Parser)]
#[command(
    name = "hoplens",
    version,
    about = "Network diagnostics: ping, traceroute report, path MTU, DNS, WHOIS, ASN, port scan",
    long_about = "Network diagnostics: ping, traceroute report, path MTU, DNS, WHOIS, ASN, port scan.\n\n\
hoplens is the command-line tool of HopLens, on the same Rust core as the app. \
Every command prints text, or one JSON document with --json; \
doctor checks every layer from the interfaces to a host and names the first that fails.",
    after_help = "Docs: https://github.com/rusnino/hoplens/blob/main/docs/cli.md"
)]
struct Cli {
    /// Print the result as one JSON document on stdout instead of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Echo Requests to a host, with loss and latency statistics.
    Ping(ping::PingArgs),
    /// Traceroute report: every hop probed for several rounds along one
    /// path (Paris flow; plain ICMP on Windows), like mtr --report.
    Trace(trace::TraceArgs),
    /// Largest packet that reaches a host without fragmentation.
    Mtu(mtu::MtuArgs),
    /// DNS query to public resolvers (or the servers given).
    Dns(lookups::DnsArgs),
    /// WHOIS for a domain, an IP address or an AS number, following referrals.
    Whois(lookups::WhoisArgs),
    /// Origin AS of an IP address (Team Cymru).
    Asn(lookups::AsnArgs),
    /// The public IPv4 and IPv6 addresses the internet sees.
    Myip(lookups::MyipArgs),
    /// Local network interfaces and their addresses.
    Netinfo,
    /// TCP connect scan of a host's ports; open web and TLS ports say what
    /// they are.
    Ports(ports::PortsArgs),
    /// The devices on a local network: ping sweep, TCP on silent addresses,
    /// service ports, names (DNS, NetBIOS), then the IPv6 neighbours.
    Lan(lan::LanArgs),
    /// Wake-on-LAN: the magic packet to a sleeping computer's MAC address.
    Wake(wake::WakeArgs),
    /// This computer's TCP and UDP sockets and the process that holds each:
    /// who listens on a port, which program talks to an address.
    Sockets(sockets::SocketsArgs),
    /// What the hosts file does (blocks, overrides of DNS); for names given,
    /// the hosts file vs the system resolver vs public DNS.
    Hosts(hosts::HostsArgs),
    /// TLS to a host: protocol, certificate chain, public and system trust
    /// (HTTPS interception), times and the first byte of a web answer.
    Tls(tls::TlsArgs),
    /// Why doesn't it work: interfaces, gateway, internet, DNS, captive
    /// portal and clock, IPv6, path MTU and a host, checked in order; -r for
    /// a report to paste into a ticket.
    Doctor(doctor::DoctorArgs),
    /// A company's services from a profile IT hands out: names, ports,
    /// certificates (TLS, STARTTLS), an intranet page and the clock against
    /// the domain controller, in one run.
    Check(check::CheckArgs),
    /// Serve these diagnostics to AI agents (Claude, Hermes and others) as
    /// Model Context Protocol tools on stdin/stdout.
    Mcp,
    /// Shell completion script (bash, zsh, fish, PowerShell, Elvish) on
    /// stdout, or all of them into a directory with --dir.
    Completions(generate::CompletionsArgs),
    /// Manual page hoplens(1) on stdout ("hoplens man | man -l -"), or every
    /// page into a directory with --dir.
    Man(generate::ManArgs),
}

fn main() -> ExitCode {
    // Rust ignores SIGPIPE, so `hoplens trace … | head` would panic on the
    // closed pipe. Restore the default, like other command-line tools: the
    // process ends quietly when the reader goes away.
    // SAFETY: called first in main, before any thread exists.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    let json = cli.json;
    let result = match cli.command {
        Command::Ping(a) => ping::run(&a, json),
        Command::Trace(a) => trace::run(&a, json),
        Command::Mtu(a) => mtu::run(&a, json),
        Command::Dns(a) => lookups::dns(&a, json),
        Command::Whois(a) => lookups::whois(&a, json),
        Command::Asn(a) => lookups::asn(&a, json),
        Command::Myip(a) => lookups::myip(&a, json),
        Command::Netinfo => netinfo::run(json),
        Command::Ports(a) => ports::run(&a, json),
        Command::Lan(a) => lan::run(&a, json),
        Command::Wake(a) => wake::run(&a, json),
        Command::Sockets(a) => sockets::run(&a, json),
        Command::Hosts(a) => hosts::run(&a, json),
        Command::Tls(a) => tls::run(&a, json),
        Command::Doctor(a) => doctor::run(&a, json),
        Command::Check(a) => check::run(&a, json),
        Command::Mcp => mcp::run(),
        Command::Completions(a) => generate::completions(&a),
        Command::Man(a) => generate::man(&a),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("hoplens: {}", error_text(&e));
            ExitCode::from(2)
        }
    }
}

/// The error and its causes, "outer: inner", without repeating a cause that
/// the message above it already quotes (lookup errors include their source).
fn error_text(e: &anyhow::Error) -> String {
    let mut out = String::new();
    for cause in e.chain() {
        let msg = cause.to_string();
        if out.ends_with(&msg) {
            continue;
        }
        if !out.is_empty() {
            out.push_str(": ");
        }
        out.push_str(&msg);
    }
    out
}

/// Print `value` as pretty JSON on stdout.
pub(crate) fn print_json(value: &impl serde::Serialize) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn json_is_accepted_after_the_command() {
        let cli =
            Cli::try_parse_from(["hoplens", "ping", "-c", "2", "example.com", "--json"]).unwrap();
        assert!(cli.json);
        assert!(matches!(cli.command, Command::Ping(_)));
    }

    #[test]
    fn errors_do_not_repeat_their_cause() {
        let io = std::io::Error::other("connection refused");
        let e = anyhow::Error::new(hoplens_lookup::LookupError::Io {
            server: "whois.iana.org:43".into(),
            source: io,
        });
        assert_eq!(error_text(&e), "whois.iana.org:43: connection refused");
        let e = anyhow::anyhow!("inner").context("outer");
        assert_eq!(error_text(&e), "outer: inner");
    }

    #[test]
    fn ipv4_and_ipv6_exclude_each_other() {
        assert!(Cli::try_parse_from(["hoplens", "trace", "-4", "-6", "example.com"]).is_err());
        assert!(Cli::try_parse_from(["hoplens", "ping", "-c", "0", "example.com"]).is_err());
    }
}

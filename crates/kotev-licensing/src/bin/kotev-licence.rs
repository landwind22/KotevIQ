//! The vendor's tool: makes the vendor key and issues licences (FR-70, FR-104). It runs on the
//! vendor's own machine and is in no installer. `docs/runbooks/issue-a-licence.md` says how.
//!
//! The private key is a file on that machine. The tool never prints it.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "a command-line tool reports to its terminal")]

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use kotev_crypto::{Entropy, OsEntropy, SigningKey};
use kotev_domain::ids::{OrgId, Uuid7};
use kotev_domain::org::Package;
use kotev_domain::time::UtcMillis;
use kotev_licensing::{ActivationChallenge, Licence, issue};
use zeroize::Zeroizing;

const USAGE: &str = "usage:
  kotev-licence new-key <private key file>
  kotev-licence public-key <private key file>
  kotev-licence issue --key <private key file> --code <activation code> --package core|extended
                      --until <YYYY-MM-DD> --out <licence file> [--organisation <ID>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args, jiff::Timestamp::now(), &OsEntropy) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String], now: jiff::Timestamp, entropy: &dyn Entropy) -> Result<String, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["new-key", file] => new_key(Path::new(file), entropy),
        ["public-key", file] => Ok(public_key(&read_key(Path::new(file))?)),
        ["issue", options @ ..] => issue_licence(options, now, entropy),
        _ => Err(USAGE.to_owned()),
    }
}

fn new_key(file: &Path, entropy: &dyn Entropy) -> Result<String, String> {
    let key = SigningKey::generate(entropy).map_err(|e| format!("no random numbers: {e}"))?;
    let seed = Zeroizing::new(hex::encode(key.to_seed().as_slice()));
    write_new(file, seed.as_bytes(), true)?;
    Ok(format!(
        "The private key is in {}. Keep it offline, with a copy in a second safe place: without it no licence can \
         be issued, and whoever has it can issue one.\nThe public key, for the release secret \
         KOTEV_LICENCE_VENDOR_PUBKEY:\n{}",
        file.display(),
        public_key(&key)
    ))
}

fn public_key(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

fn read_key(file: &Path) -> Result<SigningKey, String> {
    let unreadable = || format!("{} is not a private key made by new-key", file.display());
    let text = Zeroizing::new(fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?);
    let mut seed = Zeroizing::new([0u8; 32]);
    hex::decode_to_slice(text.trim(), seed.as_mut_slice()).map_err(|_| unreadable())?;
    Ok(SigningKey::from_seed(&seed))
}

/// Writes a file that must not exist yet, so a second run never destroys a key or a licence.
fn write_new(file: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if private { 0o600 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = private;
    let problem = |e: std::io::Error| format!("{}: {e}", file.display());
    options.open(file).map_err(problem)?.write_all(bytes).map_err(problem)
}

#[derive(Default)]
struct Options<'a> {
    key: Option<&'a str>,
    code: Option<&'a str>,
    package: Option<&'a str>,
    until: Option<&'a str>,
    out: Option<&'a str>,
    organisation: Option<&'a str>,
}

impl<'a> Options<'a> {
    fn read(words: &[&'a str]) -> Result<Self, String> {
        let mut options = Self::default();
        for pair in words.chunks(2) {
            let [name, value] = pair else { return Err(format!("{} needs a value\n{USAGE}", pair[0])) };
            let field = match *name {
                "--key" => &mut options.key,
                "--code" => &mut options.code,
                "--package" => &mut options.package,
                "--until" => &mut options.until,
                "--out" => &mut options.out,
                "--organisation" => &mut options.organisation,
                _ => return Err(format!("unknown option {name}\n{USAGE}")),
            };
            if field.replace(value).is_some() {
                return Err(format!("{name} was given twice"));
            }
        }
        Ok(options)
    }
}

fn issue_licence(words: &[&str], now: jiff::Timestamp, entropy: &dyn Entropy) -> Result<String, String> {
    let options = Options::read(words)?;
    let needed =
        |value: Option<&str>, name: &str| value.map(str::to_owned).ok_or(format!("{name} is missing\n{USAGE}"));
    let key = read_key(Path::new(&needed(options.key, "--key")?))?;
    let challenge = ActivationChallenge::parse(&needed(options.code, "--code")?).map_err(|e| e.to_string())?;
    let package = match needed(options.package, "--package")?.as_str() {
        "core" => Package::Core,
        "extended" => Package::Extended,
        _ => return Err("--package is core or extended".to_owned()),
    };
    let last_day: Date =
        needed(options.until, "--until")?.parse().map_err(|_| "--until is a date such as 2027-12-31".to_owned())?;
    let expires_at = end_of(last_day)?;
    if expires_at <= now.as_millisecond() {
        return Err("--until is in the past".to_owned());
    }
    let new_id = || new_id(now, entropy);
    let org_id: OrgId = match options.organisation {
        Some(id) => id.parse().map_err(|_| "--organisation is not an ID this tool made".to_owned())?,
        None => new_id()?.into(),
    };
    let licence = Licence {
        licence_id: new_id()?.into(),
        org_id,
        key_id: challenge.key_id,
        device_hash: challenge.device_hash,
        package,
        expires_at: UtcMillis::new(expires_at).map_err(|e| e.to_string())?,
    };
    let file = issue(&licence, &key).map_err(|e| e.to_string())?;
    let out = needed(options.out, "--out")?;
    write_new(Path::new(&out), &file, false)?;
    Ok(format!(
        "Wrote {out}: {} keys, valid to the end of {last_day} (UTC).\nLicence {}, organisation {org_id}. Give the same \
         --organisation for this customer's other PCs.",
        package.key_limit(),
        licence.licence_id
    ))
}

/// The first instant after `day`, in UTC milliseconds.
fn end_of(day: Date) -> Result<i64, String> {
    let next = day.tomorrow().and_then(|next| next.to_zoned_datetime(TimeZone::UTC));
    next.map(|at| at.timestamp().as_millisecond()).map_err(|e| format!("--until: {e}"))
}

fn new_id(now: jiff::Timestamp, entropy: &dyn Entropy) -> Result<Uuid7, String> {
    let mut random = [0u8; 10];
    entropy.fill(&mut random).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(Uuid7::from_parts(now.as_millisecond().unsigned_abs(), &random))
}

#[cfg(test)]
mod tests {
    use kotev_crypto::VerifyingKey;
    use kotev_crypto::entropy::SeededEntropy;
    use kotev_domain::ids::DeviceId;
    use kotev_licensing::{LicenceError, verify};
    use kotev_testkit::fixtures::{id, ts};

    use super::*;

    fn tool(words: &[&str]) -> Result<String, String> {
        let args: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        run(&args, "2027-01-10T09:00:00Z".parse().unwrap(), &SeededEntropy::new(5))
    }

    #[test]
    fn fr_70_a_licence_from_the_tool_passes_on_the_pc_that_showed_the_code_until_its_last_day_ends() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let (key, out) = (at("vendor.key"), at("licence.json"));
        let made = tool(&["new-key", &key]).unwrap();
        let public = tool(&["public-key", &key]).unwrap();
        assert!(made.ends_with(&public));
        assert!(!made.contains(fs::read_to_string(&key).unwrap().trim()), "the private key is never printed");

        let pc: DeviceId = id(103);
        let code = ActivationChallenge::for_device(id(3), pc).code();
        let issue = |package: &str, until: &str| {
            tool(&["issue", "--key", &key, "--code", &code, "--package", package, "--until", until, "--out", &out])
        };
        issue("extended", "2027-12-31").unwrap();

        let vendor = VerifyingKey::from_bytes(&hex::decode(public).unwrap().try_into().unwrap()).unwrap();
        let file = fs::read(&out).unwrap();
        let checked = verify(&file, &vendor, pc, ts("2027-12-31T23:59:59Z")).unwrap();
        assert_eq!((checked.licence().key_id, checked.licence().package), (id(3), Package::Extended));
        assert_eq!(verify(&file, &vendor, pc, ts("2028-01-01T00:00:00Z")), Err(LicenceError::Expired));
        assert_eq!(verify(&file, &vendor, id(104), ts("2027-06-01T00:00:00Z")), Err(LicenceError::WrongDevice));

        assert!(issue("core", "2027-12-31").is_err(), "a licence already written is kept");
        assert!(tool(&["new-key", &key]).is_err(), "a key already made is kept");
        fs::remove_file(&out).unwrap();
        assert_eq!(issue("core", "2027-01-09").unwrap_err(), "--until is in the past");
        assert_eq!(issue("gold", "2027-12-31").unwrap_err(), "--package is core or extended");
        assert!(!Path::new(&out).exists());
    }

    #[test]
    fn a_wrong_command_line_is_refused_with_a_reason() {
        assert_eq!(tool(&[]).unwrap_err(), USAGE);
        assert!(tool(&["issue", "--key"]).unwrap_err().starts_with("--key needs a value"));
        assert!(tool(&["issue", "--colour", "red"]).unwrap_err().starts_with("unknown option --colour"));
        assert!(tool(&["issue", "--out", "a", "--out", "b"]).unwrap_err().starts_with("--out was given twice"));
        assert!(tool(&["issue", "--out", "a"]).unwrap_err().starts_with("--key is missing"));
    }
}

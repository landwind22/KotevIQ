//! The vendor's tool: makes the vendor key, issues licences (FR-70, FR-104) and signs Reference Libraries (FR-94). It runs
//! on the vendor's own machine and is in no installer. `docs/runbooks/issue-a-licence.md` and
//! `docs/runbooks/make-a-reference-library.md` say how.
//!
//! The private key is a file on that machine. The tool never prints it.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "a command-line tool reports to its terminal")]

use std::collections::{BTreeMap, BTreeSet};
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
use kotev_licensing::{ActivationChallenge, Library, LibrarySource, Licence, issue, sign_library};
use serde::Deserialize;
use zeroize::Zeroizing;

const USAGE: &str = "usage:
  kotev-licence new-key <private key file>
  kotev-licence public-key <private key file>
  kotev-licence issue --key <private key file> --code <activation code> --package core|extended
                      --until <YYYY-MM-DD> --out <licence file> [--organisation <ID>]
  kotev-licence library --key <private key file> --from <folder> --number <number of this library>
                      --out <library file>";

/// Lists the sources of a library, in the folder that holds their texts.
const MANIFEST: &str = "sources.json";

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
        ["library", options @ ..] => make_library(options),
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

/// The options of one command, each once and by its name.
struct Options<'a>(BTreeMap<&'a str, &'a str>);

impl<'a> Options<'a> {
    fn read(words: &[&'a str], known: &[&str]) -> Result<Self, String> {
        let mut options = BTreeMap::new();
        for pair in words.chunks(2) {
            let [name, value] = pair else { return Err(format!("{} needs a value\n{USAGE}", pair[0])) };
            if !known.contains(name) {
                return Err(format!("unknown option {name}\n{USAGE}"));
            }
            if options.insert(*name, *value).is_some() {
                return Err(format!("{name} was given twice"));
            }
        }
        Ok(Self(options))
    }

    fn needed(&self, name: &str) -> Result<&'a str, String> {
        self.0.get(name).copied().ok_or_else(|| format!("{name} is missing\n{USAGE}"))
    }
}

fn issue_licence(words: &[&str], now: jiff::Timestamp, entropy: &dyn Entropy) -> Result<String, String> {
    let options = Options::read(words, &["--key", "--code", "--package", "--until", "--out", "--organisation"])?;
    let key = read_key(Path::new(options.needed("--key")?))?;
    let challenge = ActivationChallenge::parse(options.needed("--code")?).map_err(|e| e.to_string())?;
    let package = match options.needed("--package")? {
        "core" => Package::Core,
        "extended" => Package::Extended,
        _ => return Err("--package is core or extended".to_owned()),
    };
    let last_day: Date =
        options.needed("--until")?.parse().map_err(|_| "--until is a date such as 2027-12-31".to_owned())?;
    let expires_at = end_of(last_day)?;
    if expires_at <= now.as_millisecond() {
        return Err("--until is in the past".to_owned());
    }
    let new_id = || new_id(now, entropy);
    let org_id: OrgId = match options.0.get("--organisation") {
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
    let out = options.needed("--out")?;
    write_new(Path::new(out), &file, false)?;
    Ok(format!(
        "Wrote {out}: {} keys, valid to the end of {last_day} (UTC).\nLicence {}, organisation {org_id}. Give the same \
         --organisation for this customer's other PCs.",
        package.key_limit(),
        licence.licence_id
    ))
}

/// One entry of the manifest: a text file in UTF-8 and what the vendor recorded about it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    file: String,
    name: String,
    licence: String,
    redistribution: String,
    jurisdiction: Option<String>,
    effective_date: Option<Date>,
}

/// Signs the texts in a folder as one library. Each file in it must be in the manifest, so no text goes out without its
/// licence and its rights on record.
fn make_library(words: &[&str]) -> Result<String, String> {
    let options = Options::read(words, &["--key", "--from", "--number", "--out"])?;
    let key = read_key(Path::new(options.needed("--key")?))?;
    let folder = Path::new(options.needed("--from")?);
    let version = options.needed("--number")?.parse().map_err(|_| "--number is a whole number such as 3".to_owned())?;
    let manifest = folder.join(MANIFEST);
    let text = fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let listed: Vec<Listed> = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;

    let mut unlisted = BTreeSet::new();
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        unlisted.insert(entry.map_err(|e| format!("{}: {e}", folder.display()))?.file_name());
    }
    unlisted.remove(std::ffi::OsStr::new(MANIFEST));
    let mut sources = Vec::new();
    for Listed { file, name, licence, redistribution, jurisdiction, effective_date } in listed {
        if !unlisted.remove(std::ffi::OsStr::new(&file)) {
            return Err(format!("{MANIFEST} names {file}, which is not in the folder or is named twice"));
        }
        let text = fs::read_to_string(folder.join(&file)).map_err(|e| format!("{file}: {e}"))?;
        sources.push(LibrarySource { name, licence, redistribution, jurisdiction, effective_date, text });
    }
    if let Some(file) = unlisted.first() {
        return Err(format!("{MANIFEST} does not name {}", file.display()));
    }
    let library = Library { version, sources };
    let file = sign_library(&library, &key).map_err(|e| e.to_string())?;
    let out = options.needed("--out")?;
    write_new(Path::new(out), &file, false)?;
    Ok(format!("Wrote {out}: library {version} with {} sources.", library.sources.len()))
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
    use kotev_licensing::{LicenceError, read_library, verify};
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
    fn fr_94_a_library_from_the_tool_passes_on_a_pc_and_holds_only_what_the_manifest_names() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let (key, folder, out) = (at("vendor.key"), at("texts"), at("reference.library"));
        tool(&["new-key", &key]).unwrap();
        let public = tool(&["public-key", &key]).unwrap();
        let vendor = VerifyingKey::from_bytes(&hex::decode(public).unwrap().try_into().unwrap()).unwrap();
        fs::create_dir(&folder).unwrap();
        let write = |name: &str, text: &str| fs::write(Path::new(&folder).join(name), text).unwrap();
        let make = |number: &str| {
            let made = tool(&["library", "--key", &key, "--from", &folder, "--number", number, "--out", &out]);
            let library = fs::read(&out).ok().map(|bytes| read_library(&bytes, &vendor).unwrap());
            let _ = fs::remove_file(&out);
            made.map(|_| library.unwrap())
        };
        let listed = |file: &str, licence: &str| {
            format!(
                r#"[{{"file":"{file}","name":"Procurement Act","licence":"{licence}","redistribution":"allowed",
                     "jurisdiction":"Exampleland","effective_date":"2025-07-01"}}]"#
            )
        };

        assert!(make("1").unwrap_err().contains("sources.json"));
        write("sources.json", &listed("act.txt", "CC-BY-4.0"));
        assert!(make("1").unwrap_err().contains("names act.txt, which is not in the folder"));
        write("act.txt", "Bids stay sealed.");
        let library = make("1").unwrap();
        assert_eq!((library.version, library.sources[0].text.as_str()), (1, "Bids stay sealed."));
        assert_eq!(library.sources[0].effective_date, Some("2025-07-01".parse().unwrap()));

        write("notes.txt", "Not cleared yet.");
        assert_eq!(make("1").unwrap_err(), "sources.json does not name notes.txt");
        fs::remove_file(Path::new(&folder).join("notes.txt")).unwrap();
        write("sources.json", &listed("act.txt", ""));
        assert!(make("1").unwrap_err().starts_with("Procurement Act: licence is empty"));
        write("sources.json", &listed("act.txt", "CC-BY-4.0"));
        assert!(make("0").unwrap_err().contains("version is 0"));
        assert_eq!(make("three").unwrap_err(), "--number is a whole number such as 3");
    }

    #[test]
    fn a_wrong_command_line_is_refused_with_a_reason() {
        assert_eq!(tool(&[]).unwrap_err(), USAGE);
        assert!(tool(&["issue", "--key"]).unwrap_err().starts_with("--key needs a value"));
        assert!(tool(&["issue", "--colour", "red"]).unwrap_err().starts_with("unknown option --colour"));
        assert!(tool(&["issue", "--from", "folder"]).unwrap_err().starts_with("unknown option --from"));
        assert!(tool(&["issue", "--out", "a", "--out", "b"]).unwrap_err().starts_with("--out was given twice"));
        assert!(tool(&["issue", "--out", "a"]).unwrap_err().starts_with("--key is missing"));
    }
}

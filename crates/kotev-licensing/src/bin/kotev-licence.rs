//! The vendor's tool: makes the vendor key, issues licences (FR-70, FR-104) and signs Reference Libraries (FR-94). It runs
//! on the vendor's own machine and is in no installer. `docs/runbooks/issue-a-licence.md` and
//! `docs/runbooks/make-a-reference-library.md` say how.
//!
//! The private key is a file on that machine. The tool never prints it.
#![allow(clippy::print_stdout, clippy::print_stderr, reason = "a command-line tool reports to its terminal")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::ExitCode;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use kotev_crypto::{Entropy, OsEntropy, SigningKey, VerifyingKey, digest};
use kotev_domain::ids::{OrgId, Uuid7};
use kotev_domain::org::Package;
use kotev_domain::time::UtcMillis;
use kotev_licensing::library::{MAX_LIBRARY_BYTES, MAX_LIBRARY_NOTICE_BYTES};
use kotev_licensing::{
    ActivationChallenge, Library, LibraryNotice, LibrarySource, Licence, issue, read_library, read_library_notice,
    sign_library, sign_library_notice,
};
use serde::Deserialize;
use zeroize::Zeroizing;

const USAGE: &str = "usage:
  kotev-licence new-key <private key file>
  kotev-licence public-key <private key file>
  kotev-licence issue --key <private key file> --code <activation code> --package core|extended
                      --until <YYYY-MM-DD> --out <licence file> [--organisation <ID>]
  kotev-licence library --key <private key file> --from <folder> --number <number of this library>
                      --out <library file> [--notice-out <notice file>] [--published-on <YYYY-MM-DD>]
  kotev-licence verify-library --pubkey <hex public key> --file <library file> [--notice <notice file>]";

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
        ["library", options @ ..] => make_library(options, now),
        ["verify-library", options @ ..] => verify_library_cmd(options),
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
fn make_library(words: &[&str], now: jiff::Timestamp) -> Result<String, String> {
    let options = Options::read(words, &["--key", "--from", "--number", "--out", "--notice-out", "--published-on"])?;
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
    let notice_report = if let Some(notice_out) = options.0.get("--notice-out") {
        let published_on: Date = match options.0.get("--published-on") {
            Some(day) => day.parse().map_err(|_| "--published-on is a date such as 2026-12-31".to_owned())?,
            None => now.to_zoned_datetime(TimeZone::UTC).date(),
        };
        if Path::new(notice_out).exists() {
            return Err(format!("{notice_out}: file already exists"));
        }
        let notice = LibraryNotice::for_signed_library(&library, &file, published_on).map_err(|e| e.to_string())?;
        let notice_bytes = sign_library_notice(&notice, &key).map_err(|e| e.to_string())?;
        write_new(Path::new(out), &file, false)?;
        write_new(Path::new(notice_out), &notice_bytes, false)?;
        format!(" Wrote notice {notice_out} (published {published_on}, sha256 {}).", notice.library_sha256)
    } else {
        if options.0.contains_key("--published-on") {
            return Err("--published-on requires --notice-out".to_owned());
        }
        write_new(Path::new(out), &file, false)?;
        String::new()
    };
    Ok(format!("Wrote {out}: library {version} with {} sources.{notice_report}", library.sources.len()))
}

fn read_bounded(path: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    file.take(max_bytes as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() > max_bytes {
        return Err(format!("{path}: exceeds maximum size of {max_bytes} bytes"));
    }
    Ok(bytes)
}

fn verify_library_cmd(words: &[&str]) -> Result<String, String> {
    let options = Options::read(words, &["--pubkey", "--file", "--notice"])?;
    let pubkey_hex = options.needed("--pubkey")?.trim();
    let raw_key = hex::decode(pubkey_hex).map_err(|_| "--pubkey must be 64 hexadecimal characters".to_owned())?;
    let key_bytes: [u8; 32] =
        raw_key.try_into().map_err(|_| "--pubkey must be 64 hexadecimal characters".to_owned())?;
    let vendor = VerifyingKey::from_bytes(&key_bytes).map_err(|_| "--pubkey is not a valid Ed25519 key".to_owned())?;
    let lib_path = options.needed("--file")?;
    let lib_bytes = read_bounded(lib_path, MAX_LIBRARY_BYTES)?;
    let library = read_library(&lib_bytes, &vendor).map_err(|e| e.to_string())?;
    let lib_sha = hex::encode(digest::sha256(&lib_bytes));
    if let Some(notice_path) = options.0.get("--notice") {
        let notice_bytes = read_bounded(notice_path, MAX_LIBRARY_NOTICE_BYTES)?;
        let notice = read_library_notice(&notice_bytes, &vendor).map_err(|e| e.to_string())?;
        if notice.version != library.version
            || usize::try_from(notice.source_count).ok() != Some(library.sources.len())
            || notice.library_sha256 != lib_sha
        {
            return Err(format!("{notice_path} does not match {lib_path}"));
        }
        return Ok(format!(
            "Verified {lib_path} and {notice_path}: library {} with {} sources (sha256 {lib_sha}).",
            library.version,
            library.sources.len()
        ));
    }
    Ok(format!(
        "Verified {lib_path}: library {} with {} sources (sha256 {lib_sha}).",
        library.version,
        library.sources.len()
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

    #[test]
    fn g_40_library_notice_and_verify_library_roundtrip_and_reject_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let (key, other_key, folder, out, notice_out) =
            (at("vendor.key"), at("other.key"), at("texts"), at("ref.library"), at("ref.notice.json"));
        tool(&["new-key", &key]).unwrap();
        let other_args: Vec<String> = ["new-key", other_key.as_str()].into_iter().map(str::to_owned).collect();
        run(&other_args, "2027-01-10T09:00:00Z".parse().unwrap(), &SeededEntropy::new(6)).unwrap();
        let public = tool(&["public-key", &key]).unwrap();
        let other_public = tool(&["public-key", &other_key]).unwrap();
        assert_ne!(public, other_public);
        fs::create_dir(&folder).unwrap();
        fs::write(
            Path::new(&folder).join("sources.json"),
            r#"[{"file":"act.txt","name":"Procurement Act","licence":"CC-BY-4.0","redistribution":"allowed","jurisdiction":"Exampleland","effective_date":"2025-07-01"}]"#,
        )
        .unwrap();
        fs::write(Path::new(&folder).join("act.txt"), "Bids stay sealed.").unwrap();

        let made = tool(&[
            "library",
            "--key",
            &key,
            "--from",
            &folder,
            "--number",
            "2",
            "--out",
            &out,
            "--notice-out",
            &notice_out,
            "--published-on",
            "2026-12-31",
        ])
        .unwrap();
        assert!(made.contains("published 2026-12-31"));
        assert!(
            tool(&["verify-library", "--pubkey", &public, "--file", &out, "--notice", &notice_out])
                .unwrap()
                .contains("library 2")
        );
        assert!(tool(&["verify-library", "--pubkey", &other_public, "--file", &out, "--notice", &notice_out]).is_err());

        let other_out = at("other.library");
        tool(&["library", "--key", &key, "--from", &folder, "--number", "3", "--out", &other_out]).unwrap();
        assert!(tool(&["verify-library", "--pubkey", &public, "--file", &other_out, "--notice", &notice_out]).is_err());

        let rejected_out = at("rejected.library");
        assert!(
            tool(&[
                "library",
                "--key",
                &key,
                "--from",
                &folder,
                "--number",
                "4",
                "--out",
                &rejected_out,
                "--published-on",
                "2026-12-31",
            ])
            .is_err()
        );
        assert!(!Path::new(&rejected_out).exists());
        assert!(
            tool(&[
                "library",
                "--key",
                &key,
                "--from",
                &folder,
                "--number",
                "4",
                "--out",
                &rejected_out,
                "--notice-out",
                &notice_out,
            ])
            .is_err()
        );
        assert!(!Path::new(&rejected_out).exists());
    }

    #[test]
    fn g_40_repo_reference_library_v1_signs_and_verifies_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let (key, out, notice_out) = (at("vendor.key"), at("ref-v1.library"), at("ref-v1.notice.json"));
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference-library/v1");
        tool(&["new-key", &key]).unwrap();
        let public = tool(&["public-key", &key]).unwrap();
        let made = tool(&[
            "library",
            "--key",
            &key,
            "--from",
            corpus.to_str().unwrap(),
            "--number",
            "1",
            "--out",
            &out,
            "--notice-out",
            &notice_out,
            "--published-on",
            "2026-12-31",
        ])
        .unwrap();
        assert!(made.contains("library 1 with 6 sources"), "{made}");
        let verified = tool(&["verify-library", "--pubkey", &public, "--file", &out, "--notice", &notice_out]).unwrap();
        assert!(verified.contains("library 1 with 6 sources"), "{verified}");
        let vendor = VerifyingKey::from_bytes(&hex::decode(public).unwrap().try_into().unwrap()).unwrap();
        let parsed = read_library(&fs::read(&out).unwrap(), &vendor).unwrap();
        assert!(parsed.sources.len() >= 5);
        assert!(
            parsed
                .sources
                .iter()
                .all(|s| !s.text.trim().is_empty() && !s.licence.is_empty() && !s.redistribution.is_empty())
        );
    }
}

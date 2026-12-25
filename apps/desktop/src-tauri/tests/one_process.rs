//! One process per data folder (ADR-0045): the window and the headless reminder run never have
//! one data folder open at once, because the own-history record in the OS key store has no
//! compare-and-set.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::Pc;
use kotev_crypto::entropy::SeededEntropy;
use kotev_desktop::secrets::{MemorySecretStore, SecretName, SecretStore as _};
use kotev_desktop::{App, Config, Platform, StartError};
use kotev_domain::org::Role;
use kotev_testkit::fakes::{ManualClock, SeqIds};
use kotev_testkit::fixtures::{id, ts, tz};

const HOLDER: &str = "a_process_that_holds_a_data_folder_until_it_is_killed";
const DATA_DIR: &str = "KOTEV_TEST_HELD_DATA_DIR";
const HOLDING: &str = "holding the data folder";

#[test]
fn adr_0045_a_second_app_on_one_data_folder_is_refused_until_the_first_closes() {
    let root = tempfile::tempdir().unwrap();
    let mut pc = Pc::new(root.path(), "pc", id(1), Role::Authority, root.path(), 1);
    let empty = Arc::new(MemorySecretStore::default());
    let second = App::open(&pc.config(), Platform { secrets: empty.clone(), ..pc.platform() });
    assert_eq!(second.err(), Some(StartError::DataFolderInUse));
    assert_eq!(empty.load(SecretName::StoreKey).unwrap(), None, "the refused app made no key");
    pc.app = None;
    assert!(App::open(&pc.config(), pc.platform()).is_ok(), "the folder is free once the first app closes");
}

fn same_seeded_platform() -> Platform {
    Platform {
        secrets: Arc::new(MemorySecretStore::default()),
        clock: Arc::new(ManualClock::at(ts("2027-02-01T08:00:00Z"))),
        ids: Arc::new(SeqIds::from(1_000_000)),
        entropy: Arc::new(SeededEntropy::new(1)),
        time_zone: tz("Africa/Lagos"),
    }
}

fn config(data_dir: &Path) -> Config {
    Config { data_dir: data_dir.to_path_buf(), workpack_dir: data_dir.join("workpacks") }
}

/// The data folder `--deliver-due` opens, and the environment variable that points the binary at it.
fn headless_data_folder(root: &Path) -> (PathBuf, &'static str, PathBuf) {
    if cfg!(windows) {
        let local = root.join("local-app-data");
        (local.join("KotevIQ"), "LOCALAPPDATA", local)
    } else if cfg!(target_os = "macos") {
        let home = root.join("home");
        (home.join("Library/Application Support/KotevIQ"), "HOME", home)
    } else {
        let data_home = root.join("data-home");
        (data_home.join("KotevIQ"), "XDG_DATA_HOME", data_home)
    }
}

#[test]
fn adr_0045_another_process_is_refused_while_one_holds_the_data_folder_and_a_crash_frees_it() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("data");
    let mut holder = Command::new(std::env::current_exe().unwrap())
        .args([HOLDER, "--exact", "--ignored", "--nocapture"])
        .env(DATA_DIR, &data_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(holder.stdout.take().unwrap()).lines().map_while(Result::ok);
    assert!(said.any(|line| line == HOLDING), "the holder did not open the data folder");
    assert_eq!(App::open(&config(&data_dir), same_seeded_platform()).err(), Some(StartError::DataFolderInUse));

    holder.kill().unwrap();
    holder.wait().unwrap();
    // Windows may release a dead process's locks a little after it ends.
    let deadline = Instant::now() + Duration::from_secs(10);
    let reopened = loop {
        match App::open(&config(&data_dir), same_seeded_platform()) {
            Err(StartError::DataFolderInUse) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            reopened => break reopened,
        }
    };
    assert!(reopened.is_ok(), "the crashed holder still blocks the folder: {:?}", reopened.err());
}

#[test]
fn adr_0045_a_headless_deliver_due_run_exits_75_when_the_data_folder_is_in_use() {
    let root = tempfile::tempdir().unwrap();
    let (data_dir, env_name, env_value) = headless_data_folder(root.path());
    fs::create_dir_all(data_dir.join("workpacks")).unwrap();
    let settings = serde_json::json!({ "workpack_dir": data_dir.join("workpacks") });
    fs::write(data_dir.join("settings.json"), serde_json::to_vec(&settings).unwrap()).unwrap();

    let holder = App::open(&config(&data_dir), same_seeded_platform()).unwrap();
    let busy = Command::new(env!("CARGO_BIN_EXE_kotev-desktop"))
        .arg("--deliver-due")
        .env(env_name, &env_value)
        .output()
        .unwrap();
    assert_eq!(
        busy.status.code(),
        Some(75),
        "a busy data folder must exit 75, got {:?} stderr {}",
        busy.status.code(),
        String::from_utf8_lossy(&busy.stderr)
    );
    drop(holder);
    let free = Command::new(env!("CARGO_BIN_EXE_kotev-desktop"))
        .arg("--deliver-due")
        .env(env_name, &env_value)
        .output()
        .unwrap();
    assert_ne!(free.status.code(), Some(75), "a free data folder must not exit 75");
}

#[test]
fn adr_0045_releasing_a_data_folder_unlocks_it_even_while_another_thread_spawns_a_child() {
    let root = tempfile::tempdir().unwrap();
    let mut pc = Pc::new(root.path(), "pc", id(1), Role::Authority, root.path(), 1);
    let config = pc.config();
    pc.app = None;

    let stop = Arc::new(AtomicBool::new(false));
    let exe = std::env::current_exe().unwrap();
    let spawners: Vec<_> = (0..4)
        .map(|_| {
            let stop = stop.clone();
            let exe = exe.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = Command::new(&exe).arg("--list").env("KOTEV_LOCK_RACE_CHECK", "1").output();
                }
            })
        })
        .collect();

    for round in 0..40 {
        let app = App::open(&config, pc.platform())
            .unwrap_or_else(|err| panic!("round {round} failed to reopen after release: {err:?}"));
        drop(app);
    }

    stop.store(true, Ordering::Relaxed);
    for spawner in spawners {
        spawner.join().unwrap();
    }
}

#[test]
#[ignore = "run by adr_0045_another_process_is_refused_while_one_holds_the_data_folder_and_a_crash_frees_it"]
fn a_process_that_holds_a_data_folder_until_it_is_killed() {
    let Some(data_dir) = std::env::var_os(DATA_DIR).map(PathBuf::from) else { return };
    let _app = App::open(&config(&data_dir), same_seeded_platform()).unwrap();
    println!("{HOLDING}");
    std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
}

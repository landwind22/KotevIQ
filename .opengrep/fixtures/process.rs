// Fixture for .opengrep/rules/process.yaml. Not compiled.
use std::process::Command;

fn start() {
    // ruleid: kotev-no-shell-command
    let a = Command::new("sh").arg("-c").arg(line).spawn();
    // ruleid: kotev-no-shell-command
    let b = std::process::Command::new("cmd.exe").args(["/C", line]).spawn();
    // ruleid: kotev-no-shell-command
    let c = Command::new("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe").spawn();
    // ruleid: kotev-no-shell-command
    let d = tokio::process::Command::new("/bin/bash").spawn();

    // ok: kotev-no-shell-command
    let worker = Command::new(worker_path).arg("--stdio").spawn();
    // ok: kotev-no-shell-command
    let llama = Command::new("llama-server").args(["--host", "127.0.0.1"]).spawn();
}

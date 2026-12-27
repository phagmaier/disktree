use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

use super::{Generation, Holdings, Installed, PROFILES, STORE, installed::reason_in};

const RUN_AS_ROOT: &str = "/run/current-system/sw/bin/run0";
const NIX_ENV: &str = "/run/current-system/sw/bin/nix-env";
const NIX_STORE: &str = "/run/current-system/sw/bin/nix-store";
const STOPPED: &str = "It was stopped.";

pub trait Machine: Send + Sync {
    fn installed(&self) -> Result<Installed, String>;
    fn packages_on_disk(&self) -> io::Result<HashSet<String>>;
    fn run(&self, command: Command) -> Result<(), String>;
    fn stop(&self);
}

#[derive(Default)]
pub struct ThisMachine {
    running: Mutex<Running>,
}

#[derive(Default)]
struct Running {
    child: Option<Child>,
    is_stopped: bool,
}

pub struct Removal {
    pub generations: usize,
    pub packages: usize,
    pub problem: Option<String>,
    pub has_changed: bool,
    pub holdings: Result<Arc<Holdings>, String>,
    pub on_disk: Option<HashSet<String>>,
}

impl Machine for ThisMachine {
    fn installed(&self) -> Result<Installed, String> {
        Installed::read()
    }

    fn packages_on_disk(&self) -> io::Result<HashSet<String>> {
        fs::read_dir(STORE)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    fn run(&self, mut command: Command) -> Result<(), String> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let errors = {
            let mut running = self.running.lock().unwrap();
            if running.is_stopped {
                return Err(STOPPED.to_owned());
            }
            let mut child = command.spawn().map_err(|error| {
                let program = command.get_program().to_string_lossy();
                format!("{program} couldn't start: {error}.")
            })?;
            let errors = child.stderr.take();
            running.child = Some(child);
            errors
        };
        let mut said = Vec::new();
        if let Some(mut errors) = errors {
            let _ = errors.read_to_end(&mut said);
        }
        let Some(mut child) = self.running.lock().unwrap().child.take() else {
            return Err(STOPPED.to_owned());
        };
        match child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(_) => Err(explain(reason_in(&said))),
            Err(error) => Err(format!("{error}.")),
        }
    }

    fn stop(&self) {
        let mut running = self.running.lock().unwrap();
        running.is_stopped = true;
        if let Some(mut child) = running.child.take()
            && child.kill().is_ok()
        {
            let _ = child.wait();
        }
    }
}

fn explain(reason: String) -> String {
    if reason.contains("Access denied") {
        "The password prompt was cancelled or refused.".to_owned()
    } else if reason.contains("nteractive authentication required") {
        "No password prompt could be shown.".to_owned()
    } else {
        format!("{reason}.")
    }
}

fn delete_generations(generations: &[Generation]) -> Command {
    let numbers = generations
        .iter()
        .map(|generation| generation.number.to_string());
    let mut command = Command::new(RUN_AS_ROOT);
    command
        .args(["--reset-timestamp", "--chdir=/", NIX_ENV])
        .arg("--profile")
        .arg(format!("{PROFILES}/system"))
        .arg("--delete-generations")
        .args(numbers);
    command
}

fn collect_unused() -> Command {
    let mut command = Command::new(NIX_STORE);
    command.arg("--gc").env("NIX_USER_CONF_FILES", "");
    command
}

pub fn remove(machine: &dyn Machine, reviewed: &[Generation], kept: usize) -> Removal {
    let before = machine.packages_on_disk().ok();
    let mut was_tried = false;
    let mut is_deleted = false;
    let mut run = || {
        if before.is_none() {
            return Err("The Nix store couldn't be read.".to_owned());
        }
        check(machine, reviewed, kept)?;
        was_tried = true;
        if !reviewed.is_empty() {
            machine.run(delete_generations(reviewed))?;
            is_deleted = true;
        }
        machine.run(collect_unused())
    };
    let result = run();
    let is_finished = result.is_ok();
    let holdings = machine
        .installed()
        .map(|installed| Arc::new(Holdings::new(installed)));
    let generations = match &holdings {
        Ok(holdings) if was_tried => {
            let is_gone = |generation: &&Generation| find(holdings, generation).is_none();
            reviewed.iter().filter(is_gone).count()
        }
        Err(_) if is_deleted => reviewed.len(),
        _ => 0,
    };
    let on_disk = machine.packages_on_disk().ok();
    let packages = before
        .as_ref()
        .zip(on_disk.as_ref())
        .map_or(0, |(before, after)| before.difference(after).count());
    Removal {
        generations,
        packages,
        problem: result.err(),
        has_changed: is_finished || generations + packages > 0,
        holdings,
        on_disk,
    }
}

fn check(machine: &dyn Machine, reviewed: &[Generation], kept: usize) -> Result<(), String> {
    let installed = machine.installed()?;
    if reviewed.is_empty() {
        return Ok(());
    }
    if installed.running.is_none() || installed.booted.is_none() || installed.current.is_none() {
        return Err("Nix couldn't identify the generations that must be kept.".to_owned());
    }
    let now = Holdings::new(installed);
    let is_removable = |generation| {
        find(&now, generation).is_some_and(|(position, found)| !found.is_kept(position, kept))
    };
    if reviewed.iter().all(is_removable) {
        Ok(())
    } else {
        Err("The system generations changed after you reviewed them.".to_owned())
    }
}

fn find<'a>(holdings: &'a Holdings, wanted: &Generation) -> Option<(usize, &'a Generation)> {
    holdings
        .generations
        .iter()
        .enumerate()
        .find(|(_, generation)| {
            generation.number == wanted.number
                && generation.created == wanted.created
                && generation.system == wanted.system
        })
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_failed_command_gives_its_last_line_as_the_reason() {
        let machine = ThisMachine::default();
        assert_eq!(machine.run(shell("echo fine >&2")), Ok(()));
        let failed = |script| machine.run(shell(script)).unwrap_err();
        assert_eq!(failed("echo first >&2; echo busy. >&2; exit 1"), "busy.");
        assert_eq!(
            failed("echo 'Failed to start transient service unit: Access denied' >&2; exit 1"),
            "The password prompt was cancelled or refused."
        );
    }

    #[test]
    fn stopping_ends_a_command_that_still_waits() {
        let machine = Arc::new(ThisMachine::default());
        let waiting = machine.clone();
        let command = thread::spawn(move || waiting.run(shell("exec sleep 986.5")));
        while machine.running.lock().unwrap().child.is_none() {
            thread::sleep(Duration::from_millis(1));
        }
        machine.stop();
        assert_eq!(command.join().unwrap(), Err(STOPPED.to_owned()));
        let folder = tempfile::tempdir().unwrap();
        let mark = folder.path().join("mark");
        let late = machine.run(shell(&format!("touch {}", mark.display())));
        assert_eq!(late, Err(STOPPED.to_owned()));
        assert!(!mark.exists());
    }
}

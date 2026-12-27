use std::{
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde::Deserialize;

const PATIENCE: Duration = Duration::from_secs(1);
const QUESTION: &[u8] = b"j/getoption animations:enabled";

#[derive(Default)]
pub struct Motion {
    is_reduced: Arc<AtomicBool>,
    hyprland: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "bool")]
    is_animated: bool,
}

impl Motion {
    pub fn of_desktop() -> Self {
        let socket = || {
            let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
            let instance = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
            Some(runtime.join("hypr").join(instance).join(".socket.sock"))
        };
        let motion = Self {
            hyprland: socket(),
            ..Self::default()
        };
        motion.refresh();
        motion
    }

    pub fn reduced() -> Self {
        Self {
            is_reduced: Arc::new(true.into()),
            hyprland: None,
        }
    }

    #[cfg(test)]
    fn of_hyprland(socket: PathBuf) -> Self {
        Self {
            hyprland: Some(socket),
            ..Self::default()
        }
    }

    pub fn is_reduced(&self) -> bool {
        self.is_reduced.load(Ordering::Relaxed)
    }

    pub fn refresh(&self) -> Option<JoinHandle<()>> {
        let socket = self.hyprland.clone()?;
        let is_reduced = self.is_reduced.clone();
        Some(thread::spawn(move || {
            if let Some(is_animated) = ask(&socket) {
                is_reduced.store(!is_animated, Ordering::Relaxed);
            }
        }))
    }
}

fn ask(socket: &Path) -> Option<bool> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    stream.write_all(QUESTION).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let answer: Answer = serde_json::from_slice(&answer).ok()?;
    Some(answer.is_animated)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    fn reduced_after(answer: &'static str) -> bool {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let hyprland = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut question = vec![0; QUESTION.len()];
            stream.read_exact(&mut question).unwrap();
            assert_eq!(question, QUESTION);
            stream.write_all(answer.as_bytes()).unwrap();
        });
        let motion = Motion::of_hyprland(socket);
        motion.refresh().unwrap().join().unwrap();
        hyprland.join().unwrap();
        motion.is_reduced()
    }

    #[test]
    fn motion_follows_the_desktops_animation_switch() {
        assert!(reduced_after(
            r#"{"option": "animations:enabled", "bool": false, "set": true }"#
        ));
        assert!(!reduced_after(
            r#"{"option": "animations:enabled", "bool": true, "set": true }"#
        ));
        assert!(!reduced_after("no such option"));
        let missing = Motion::of_hyprland("/nonexistent/socket".into());
        missing.refresh().unwrap().join().unwrap();
        assert!(!missing.is_reduced());
    }
}

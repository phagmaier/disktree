use std::{
    env,
    error::Error,
    fs::File,
    io,
    os::fd::AsFd,
    process::{ExitCode, exit},
    sync::Mutex,
    thread,
};

use disktree_scanner::{
    disk::BlockDevice,
    host,
    protocol::Message,
    scan::{self, scan},
};
use rustix::event::{PollFd, PollFlags, poll};

fn main() -> ExitCode {
    if env::args_os().len() > 1 {
        eprintln!("disktree-scan takes no options; disktree runs it");
        return ExitCode::from(2);
    }
    let output = match io::stdout().as_fd().try_clone_to_owned() {
        Ok(output) => Mutex::new(File::from(output)),
        Err(_) => return ExitCode::FAILURE,
    };
    let send = |message: Message| message.write(&mut *output.lock().unwrap());
    let result = prepare().and_then(|(disk, boot)| {
        thread::spawn(exit_with_the_reader);
        Ok(scan(&disk, boot, send)?)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = send(Message::Failed(error.to_string()));
            ExitCode::FAILURE
        }
    }
}

fn prepare() -> Result<(BlockDevice, Option<scan::BootFiles>), Box<dyn Error>> {
    host::forbid_tracing()?;
    let mounts = host::mounts()?;
    let path = host::root_disk(&mounts)?;
    let disk = BlockDevice::open(path)
        .map_err(|error| format!("{} couldn't be opened: {error}", path.display()))?;
    let boot = host::boot_files(&mounts).unwrap_or_default();
    host::drop_extra_access()?;
    Ok((disk, boot))
}

fn exit_with_the_reader() {
    let output = io::stdout();
    loop {
        let mut watched = [PollFd::new(&output, PollFlags::empty())];
        let polled = poll(&mut watched, None);
        let closed = PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL;
        if polled.is_ok() && watched[0].revents().intersects(closed) {
            exit(1);
        }
    }
}

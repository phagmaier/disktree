use std::{fs, path::Path, sync::Arc};

use disktree::{
    APP_ID,
    app::App,
    cleanup::Home,
    motion::Motion,
    nix::ThisMachine,
    scan::{self, Scan},
    theme, window_options,
};

fn is_account_home(folder: &Path, uid: u32, accounts: &str) -> bool {
    if !folder.is_absolute() || folder.file_name().is_none() {
        return false;
    }
    accounts.lines().any(|entry| {
        let mut fields = entry.split(':');
        fields.nth(2).and_then(|id| id.parse::<u32>().ok()) == Some(uid)
            && fields.nth(2).is_some_and(|home| Path::new(home) == folder)
    })
}

fn main() -> eframe::Result {
    eframe::run_native(
        APP_ID,
        window_options(),
        Box::new(|creation| {
            let app = App::scanning(&creation.egui_ctx, Scan::installed);
            let folder = scan::home();
            let app = app
                .with_motion(Motion::of_desktop())
                .following_theme(&creation.egui_ctx, theme::published_file(&folder));
            let uid = rustix::process::getuid().as_raw();
            let accounts = fs::read_to_string("/etc/passwd").unwrap_or_default();
            let app = if is_account_home(&folder, uid, &accounts) {
                app.acting_in(Home::at(folder))
                    .managing(Arc::new(ThisMachine::default()))
            } else {
                app
            };
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_cannot_give_cleanup_a_different_home() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        let accounts = format!("user:x:1000:100::{}:/bin/sh\n", home.display());
        assert!(is_account_home(&home, 1000, &accounts));
        assert!(!is_account_home(&home, 1001, &accounts));
        assert!(!is_account_home(folder.path(), 1000, &accounts));
        assert!(!is_account_home(
            Path::new("/"),
            1000,
            "user:x:1000:100::/:"
        ));
    }
}

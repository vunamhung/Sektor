use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;

/// Installs a panic hook that logs panic details and appends them to `crash.log`.
pub fn install_panic_hook(log_dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = format!("application panic: {info}\n");
        tracing::error!("{message}");

        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("crash.log"))
        {
            let _ = file.write_all(message.as_bytes());
        }

        previous(info);
    }));
}

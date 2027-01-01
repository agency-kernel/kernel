//! The text of a PDF somebody hands in, read on our own server (ADR 031): nothing leaves the platform and nothing is
//! kept. The file is untrusted, and a small one can unpack to gigabytes, so it is read in a process of its own
//! ([`child`]) with no environment, little memory and little time ([`Reader`]). Whatever goes wrong there, the answer is
//! that nothing was read. A scan has no text: it reads as nothing too.
mod dates;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use rustix::process::{Resource, Rlimit, setrlimit};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;

pub use dates::date_after;

/// The argument that makes the platform's binary a reader ([`child`]) instead of a server.
pub const ARGUMENT: &str = "read-document";

/// What one reader may take: memory (the binary's own mapping included) and processor time.
const MEMORY_BYTES: u64 = 256 << 20;
const PROCESSOR_SECONDS: u64 = 4;
/// How long a caller waits for the text, the wait for a free reader included.
const WAIT: Duration = Duration::from_secs(8);
/// The text kept of a document: a date stands near its top or its end, on a page or two.
const TEXT_BYTES: u64 = 64 << 10;
/// Readers at once, whoever asks: the others wait their turn. They share the server's memory.
static TURNS: Semaphore = Semaphore::const_new(1);

/// The reader's whole life: the PDF on its input, its text on its output. Its limits are set before a byte is read; when
/// they cannot be, it reads nothing.
pub fn child() -> Result<(), String> {
    let most = |n| Rlimit {
        current: Some(n),
        maximum: Some(n),
    };
    for (what, n) in [
        (Resource::As, MEMORY_BYTES),
        (Resource::Cpu, PROCESSOR_SECONDS),
        // It writes no file, its own memory after a crash included.
        (Resource::Fsize, 0),
        (Resource::Core, 0),
    ] {
        setrlimit(what, most(n)).map_err(|e| format!("limits: {e}"))?;
    }
    let mut bytes = vec![];
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let text = pdf_extract::extract_text_from_mem(&bytes).map_err(|e| e.to_string())?;
    std::io::stdout()
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())
}

/// Starts a reader for each document.
pub struct Reader {
    /// The binary that runs [`child`] when started with [`ARGUMENT`].
    pub program: PathBuf,
}

impl Reader {
    /// The text of a PDF, or nothing when it is no PDF, holds none, or asks for more than a reader may take.
    pub async fn text(&self, bytes: &[u8]) -> Option<String> {
        if !bytes.starts_with(b"%PDF-") {
            return None;
        }
        // Dropping the future at the end of the wait kills the reader.
        let text = tokio::time::timeout(WAIT, self.read(bytes)).await.ok()??;
        (!text.trim().is_empty()).then_some(text)
    }

    async fn read(&self, bytes: &[u8]) -> Option<String> {
        let _turn = TURNS.acquire().await.ok()?;
        let mut reader = tokio::process::Command::new(&self.program)
            .arg(ARGUMENT)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let (mut to, from) = (reader.stdin.take()?, reader.stdout.take()?);
        let give = async move {
            let given = to.write_all(bytes).await;
            drop(to);
            given
        };
        let mut text = vec![];
        let mut from = from.take(TEXT_BYTES);
        let (given, taken) = tokio::join!(give, from.read_to_end(&mut text));
        given.ok()?;
        taken.ok()?;
        drop(from);
        // A long text leaves the reader writing to nobody: what came is enough.
        let whole = (text.len() as u64) < TEXT_BYTES;
        if whole && !reader.wait().await.ok()?.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&text).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader of this script instead of the platform's binary.
    async fn answers(name: &str, script: &str) -> Option<String> {
        use std::os::unix::fs::PermissionsExt;
        let program = std::env::temp_dir().join(format!("reader-{name}-{}", std::process::id()));
        std::fs::write(&program, format!("#!/bin/sh\ncat > /dev/null\n{script}\n"))
            .expect("script");
        let mode = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(&program, mode).expect("mode");
        let reader = Reader { program };
        let text = reader.text(b"%PDF-1.4").await;
        assert_eq!(reader.text(b"%PNG").await, None, "NO PDF WAS READ");
        std::fs::remove_file(&reader.program).expect("removed");
        text
    }

    #[tokio::test]
    async fn a_reader_knows_nothing_of_the_server_and_is_not_waited_for() {
        let read = answers("prints", "echo Issued").await;
        assert_eq!(read.as_deref(), Some("Issued\n"));
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let env = answers("env", "env").await.expect("the shell's own");
        assert!(!env.contains("CARGO_"), "THE SERVER'S ENVIRONMENT: {env}");
        let failed = answers("fails", "echo Issued; exit 1").await;
        assert_eq!(failed, None, "HALF A READING");
        let long = answers("long", "exec yes").await.expect("its start");
        assert_eq!(long.len() as u64, TEXT_BYTES, "THE TEXT KEPT");
        let asked = std::time::Instant::now();
        assert_eq!(answers("hangs", "exec sleep 30").await, None);
        assert!(asked.elapsed() < WAIT * 2, "WAITED: {:?}", asked.elapsed());
    }
}

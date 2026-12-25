//! Downloads: resumed where they stopped — after a pause, a dropped
//! connection or a crash, the partial file waits in the cache — verified,
//! and, for whoever installs while it downloads, streamed to them as the
//! bytes arrive.

use crate::plans::progress::{CANCELLED, Cancel};
use crate::sources::http::{agent, hex, ok};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// HTTP's answer to a `Range` request it honors, and to one past the end (all there).
const PARTIAL_CONTENT: u16 = 206;
const RANGE_NOT_SATISFIABLE: u16 = 416;
/// Bytes read between progress reports and pause checks.
const CHUNK: usize = 64 * 1024;
/// Chunks the download may be ahead of the one installing it.
const PIPE_DEPTH: usize = 64;
/// The installer stopped reading (its own error says why).
const PIPE_CLOSED: &str = "the installing side stopped";
/// The server can't resume a streamed download: it has to start over.
const NO_RESUME: &str = "the server can't resume this download — it starts over next time";

/// The download's bytes, for the one installing it while it downloads.
pub struct Pipe {
    rx: Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    at: usize,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at == self.chunk.len() {
            match self.rx.recv() {
                Ok(chunk) => (self.chunk, self.at) = (chunk, 0),
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.chunk.len() - self.at);
        buf[..n].copy_from_slice(&self.chunk[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Downloads `url` to `dest` (see [`stream`]).
pub fn download(
    url: &str,
    dest: &Path,
    sha256: Option<&str>,
    cancel: &Cancel,
    progress: &dyn Fn(u64, Option<u64>),
) -> Result<(), String> {
    stream(
        url,
        dest,
        sha256,
        cancel,
        progress,
        None::<fn(&mut Pipe) -> Result<(), String>>,
    )
}

/// Downloads `url` to `dest` — on from what `dest` already has — telling
/// `progress(done, total)`; `consume`, when given, gets every byte as it
/// comes (on its own thread). When `sha256` (hex) is given the file must
/// have it. The partial file stays for next time unless the download was
/// cancelled or is damaged.
pub fn stream<F>(
    url: &str,
    dest: &Path,
    sha256: Option<&str>,
    cancel: &Cancel,
    progress: &dyn Fn(u64, Option<u64>),
    consume: Option<F>,
) -> Result<(), String>
where
    F: FnOnce(&mut Pipe) -> Result<(), String> + Send,
{
    let result = std::thread::scope(|scope| {
        let (tx, consumer) = match consume {
            Some(f) => {
                let (tx, rx) = sync_channel(PIPE_DEPTH);
                (
                    Some(tx),
                    Some(scope.spawn(move || {
                        let mut pipe = Pipe {
                            rx,
                            chunk: Vec::new(),
                            at: 0,
                        };
                        f(&mut pipe)?;
                        // A decoder may finish at its format's end marker
                        // before the HTTP body or archive metadata ends.
                        // Keep reading until fetch has hashed and saved every
                        // byte. Failure/cancellation still comes from fetch;
                        // a failed decoder returns its own error above.
                        std::io::copy(&mut pipe, &mut std::io::sink())
                            .map_err(|error| error.to_string())?;
                        Ok(())
                    })),
                )
            }
            None => (None, None),
        };
        let fetched = fetch(url, dest, sha256, cancel, progress, tx.as_ref());
        drop(tx);
        let consumed = consumer.map_or(Ok(()), |c| {
            c.join()
                .unwrap_or_else(|_| Err("installing stopped".into()))
        });
        match (fetched, consumed) {
            (Ok(()), consumed) => consumed,
            (Err(e), Err(why)) if e == PIPE_CLOSED => Err(why),
            (Err(e), _) => Err(e),
        }
    });
    if let Err(e) = &result
        && (e == CANCELLED || e.contains(DAMAGED) || e == NO_RESUME)
    {
        let _ = std::fs::remove_file(dest);
    }
    result
}

/// What a download that doesn't have its hash is called.
const DAMAGED: &str = "the download is damaged";

fn fetch(
    url: &str,
    dest: &Path,
    sha256: Option<&str>,
    cancel: &Cancel,
    progress: &dyn Fn(u64, Option<u64>),
    pipe: Option<&SyncSender<Vec<u8>>>,
) -> Result<(), String> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let at = |e: std::io::Error| format!("{}: {e}", dest.display());
    let mut file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dest)
        .map_err(at)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    // What a run before this one left: hashed, and handed on first.
    let mut done = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(at)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        send(pipe, &buf[..n])?;
        done += n as u64;
    }
    // A cached file with the exact published digest is already complete.
    // Avoid a pointless network request (and allow an offline install).
    if sha256.is_some() && verify(url, hash.clone(), sha256).is_ok() {
        cancel.check()?;
        progress(done, Some(done));
        return Ok(());
    }
    let mut total = None;
    // One connection per stretch between pauses: a pause closes it, so the
    // download really stops; going on asks for the rest.
    loop {
        cancel.check()?;
        let mut req = agent().get(url);
        if done > 0 {
            req = req.header("Range", &format!("bytes={done}-"));
        }
        let resp = req.call().map_err(|e| format!("{url}: {e}"))?;
        let status = resp.status().as_u16();
        if done > 0 && status == RANGE_NOT_SATISFIABLE {
            return verify(url, hash, sha256);
        }
        let resp = ok(url, resp)?;
        if done > 0 && status != PARTIAL_CONTENT {
            // The server sends it all again: fine for a file, not for a stream already handed on.
            if pipe.is_some() {
                return Err(NO_RESUME.into());
            }
            file.set_len(0).map_err(at)?;
            file.seek(SeekFrom::Start(0)).map_err(at)?;
            (hash, done) = (Sha256::new(), 0);
        }
        let length: Option<u64> = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        total = total.or(length.map(|l| l + done));
        let mut body = resp.into_body().into_reader();
        while !cancel.is_paused() {
            cancel.check()?;
            let n = body.read(&mut buf).map_err(|e| format!("{url}: {e}"))?;
            if n == 0 {
                return verify(url, hash, sha256);
            }
            file.write_all(&buf[..n]).map_err(at)?;
            hash.update(&buf[..n]);
            send(pipe, &buf[..n])?;
            done += n as u64;
            progress(done, total);
        }
    }
}

fn send(pipe: Option<&SyncSender<Vec<u8>>>, bytes: &[u8]) -> Result<(), String> {
    match pipe {
        Some(tx) => tx.send(bytes.to_vec()).map_err(|_| PIPE_CLOSED.to_string()),
        None => Ok(()),
    }
}

/// The finished download's hash against the one it must have.
fn verify(url: &str, hash: Sha256, sha256: Option<&str>) -> Result<(), String> {
    let Some(want) = sha256 else { return Ok(()) };
    let got = hex(&hash.finalize());
    if got.eq_ignore_ascii_case(want) {
        Ok(())
    } else {
        Err(format!("{url}: {DAMAGED} (sha256 {got}, not {want})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_early_consumer_does_not_interrupt_verified_download() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("archive");
        // Archive decoders may finish before trailing metadata is read. Make
        // the unread trailer larger than the channel so this is deterministic.
        let bytes = vec![b'a'; CHUNK * (PIPE_DEPTH + 3)];
        std::fs::write(&path, &bytes).unwrap();
        let digest = hex(&Sha256::digest(&bytes));
        stream(
            "offline://no-network",
            &path,
            Some(&digest),
            &Cancel::default(),
            &|_, _| {},
            Some(|pipe: &mut Pipe| {
                let mut prefix = [0; 5];
                pipe.read_exact(&mut prefix).unwrap();
                assert_eq!(&prefix, b"aaaaa");
                Ok(())
            }),
        )
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn early_consumer_does_not_hide_unverified_or_cancelled_downloads() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("archive");
        let bytes = vec![b'a'; CHUNK * (PIPE_DEPTH + 3)];
        std::fs::write(&path, &bytes).unwrap();
        let stop = |_pipe: &mut Pipe| Ok(());
        assert!(
            stream(
                "offline://no-network",
                &path,
                Some(&"0".repeat(64)),
                &Cancel::default(),
                &|_, _| {},
                Some(stop),
            )
            .is_err()
        );
        let cancel = Cancel::default();
        cancel.cancel();
        let digest = hex(&Sha256::digest(&bytes));
        assert_eq!(
            stream(
                "offline://no-network",
                &path,
                Some(&digest),
                &cancel,
                &|_, _| {},
                Some(stop),
            )
            .unwrap_err(),
            CANCELLED
        );
    }

    #[test]
    fn failed_consumer_preserves_its_diagnostic() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("archive");
        let bytes = vec![b'a'; CHUNK * (PIPE_DEPTH + 3)];
        std::fs::write(&path, &bytes).unwrap();
        let digest = hex(&Sha256::digest(&bytes));
        assert_eq!(
            stream(
                "offline://no-network",
                &path,
                Some(&digest),
                &Cancel::default(),
                &|_, _| {},
                Some(|_pipe: &mut Pipe| Err("archive parser failed".into()))
            )
            .unwrap_err(),
            "archive parser failed"
        );
    }

    #[test]
    #[ignore = "requires locally downloaded public SDK archive and exact published digest"]
    fn real_sdk_archive_streams_and_verifies() {
        let path = std::path::PathBuf::from(std::env::var("YOG_ARCHIVE_FIXTURE").unwrap());
        let published_digest = std::env::var("YOG_ARCHIVE_SHA256").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let cached = temp.path().join("archive.zip");
        std::fs::copy(path, &cached).unwrap();
        let cancel = Cancel::default();
        let staging = temp.path().join("staging");
        stream(
            "offline://no-network",
            &cached,
            Some(&published_digest),
            &cancel,
            &|_, _| {},
            Some(|pipe: &mut Pipe| {
                crate::install::archive::unpack_stream(
                    pipe,
                    crate::install::archive::Kind::Zip,
                    &staging,
                    true,
                    &cancel,
                )
            }),
        )
        .unwrap();
        assert!(std::fs::read_dir(staging).unwrap().next().is_some());
    }

    #[test]
    fn verified_cache_works_offline_for_file_and_stream() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("archive");
        let bytes = b"the exact cached archive";
        std::fs::write(&path, bytes).unwrap();
        let digest = hex(&Sha256::digest(bytes));
        let url = "offline://no-network";
        let cancel = Cancel::default();
        download(url, &path, Some(&digest), &cancel, &|_, _| {}).unwrap();
        stream(
            url,
            &path,
            Some(&digest),
            &cancel,
            &|_, _| {},
            Some(|pipe: &mut Pipe| {
                let mut actual = Vec::new();
                pipe.read_to_end(&mut actual).unwrap();
                assert_eq!(actual, bytes);
                Ok(())
            }),
        )
        .unwrap();
        // An unknown digest is not proof of completeness.
        assert!(download(url, &path, Some(&"0".repeat(64)), &cancel, &|_, _| {}).is_err());
    }
}

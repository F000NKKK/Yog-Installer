//! Unpacking archives into a staging directory, optionally dropping their top folder.
//! Tar formats stream as they arrive; ZIP uses its central directory to retain modes.

use crate::plans::progress::{CANCELLED, Cancel};
use std::io::{Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

/// How an archive is packed, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    TarGz,
    TarXz,
    TarZst,
}

impl Kind {
    /// The kind a file named `name` is; none when it isn't an archive.
    pub fn of(name: &str) -> Option<Self> {
        let n = name.to_ascii_lowercase();
        if n.ends_with(".zip") {
            Some(Self::Zip)
        } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if n.ends_with(".tar.xz") {
            Some(Self::TarXz)
        } else if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
            Some(Self::TarZst)
        } else {
            None
        }
    }
}

/// Unpacks the archive file `archive` into `dest` (see [`unpack_stream`]).
pub fn unpack(
    archive: &Path,
    kind: Kind,
    dest: &Path,
    strip: bool,
    cancel: &Cancel,
) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let reader = std::io::BufReader::new(file);
    let result = if kind == Kind::Zip {
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        unzip(reader, dest, strip, cancel)
    } else {
        unpack_stream(reader, kind, dest, strip, cancel)
    };
    result.map_err(|error| {
        if error == CANCELLED {
            error
        } else {
            format!("{}: {error}", archive.display())
        }
    })
}

/// Unpacks what `reader` gives into `dest`; `strip` drops the top folder.
/// ZIP readers must be temporarily spooled to access the central directory.
pub fn unpack_stream(
    reader: impl Read,
    kind: Kind,
    dest: &Path,
    strip: bool,
    cancel: &Cancel,
) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    match kind {
        Kind::Zip => spool_zip(reader, dest, strip, cancel),
        Kind::TarGz => untar(flate2::read::GzDecoder::new(reader), dest, strip, cancel)
            .map_err(|e| e.to_string()),
        Kind::TarXz => untar(lzma_rust2::XzReader::new(reader, true), dest, strip, cancel)
            .map_err(|e| e.to_string()),
        Kind::TarZst => {
            let decoder = ruzstd::decoding::StreamingDecoder::new(reader)
                .map_err(|error| error.to_string())?;
            untar(decoder, dest, strip, cancel).map_err(|error| error.to_string())
        }
    }
}

/// `path` inside `dest`, a top folder dropped if `strip`; none for what would land outside.
fn inside(dest: &Path, path: &Path, strip: bool) -> Option<PathBuf> {
    let parts: Vec<Component> = path.components().collect();
    if parts
        .iter()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let rest: PathBuf = parts.into_iter().skip(usize::from(strip)).collect();
    (!rest.as_os_str().is_empty()).then(|| dest.join(rest))
}

fn untar(reader: impl Read, dest: &Path, strip: bool, cancel: &Cancel) -> std::io::Result<()> {
    let mut tar = tar::Archive::new(reader);
    tar.set_preserve_permissions(true);
    for entry in tar.entries()? {
        cancel.check().map_err(std::io::Error::other)?;
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let Some(to) = inside(dest, &path, strip) else {
            continue;
        };
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        entry.unpack(&to)?;
    }
    Ok(())
}

/// A generic ZIP stream needs a seekable backing file. The installer uses its
/// verified download cache directly, so normal installs never spool twice.
fn spool_zip(reader: impl Read, dest: &Path, strip: bool, cancel: &Cancel) -> Result<(), String> {
    let mut file = tempfile::tempfile_in(dest).map_err(|error| error.to_string())?;
    let mut buffer = vec![0u8; 64 * 1024];
    copy_checked(reader, &mut file, &mut buffer, cancel)?;
    file.rewind().map_err(|error| error.to_string())?;
    unzip(file, dest, strip, cancel)
}

/// The central directory (not the local file headers) holds Unix permission
/// bits, including the executable bit required by shell scripts and tools.
fn unzip(
    reader: impl Read + Seek,
    dest: &Path,
    strip: bool,
    cancel: &Cancel,
) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(reader).map_err(|error| error.to_string())?;
    let mut buffer = vec![0u8; 64 * 1024];
    for index in 0..archive.len() {
        cancel.check()?;
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(to) = entry
            .enclosed_name()
            .and_then(|path| inside(dest, &path, strip))
        else {
            continue;
        };
        if entry.is_dir() {
            std::fs::create_dir_all(&to).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        let mut out =
            std::fs::File::create(&to).map_err(|error| format!("{}: {error}", to.display()))?;
        copy_checked(&mut entry, &mut out, &mut buffer, cancel)?;
        #[cfg(unix)]
        if entry.is_file()
            && let Some(mode) = entry.unix_mode()
        {
            use std::os::unix::fs::PermissionsExt;
            // Never install special privilege or sticky bits from a ZIP.
            out.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))
                .map_err(|error| error.to_string())?;
        }
    }
    cancel.check()
}

fn copy_checked(
    mut reader: impl Read,
    mut writer: impl Write,
    buffer: &mut [u8],
    cancel: &Cancel,
) -> Result<(), String> {
    loop {
        cancel.check()?;
        let size = reader.read(buffer).map_err(|error| error.to_string())?;
        if size == 0 {
            return Ok(());
        }
        writer
            .write_all(&buffer[..size])
            .map_err(|error| error.to_string())?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        assert_eq!(
            Kind::of("OpenJDK21U-jdk_x64_linux.tar.gz"),
            Some(Kind::TarGz)
        );
        assert_eq!(
            Kind::of("zig-x86_64-linux-0.13.0.tar.xz"),
            Some(Kind::TarXz)
        );
        assert_eq!(Kind::of("data.tar.zst"), Some(Kind::TarZst));
        assert_eq!(Kind::of("bundle.tzst"), Some(Kind::TarZst));
        assert_eq!(Kind::of("jdk.ZIP"), Some(Kind::Zip));
        assert_eq!(Kind::of("Yog.IDLE_2.0.0_amd64.AppImage"), None);
    }

    #[test]
    fn nothing_lands_outside() {
        let dest = Path::new("/d");
        assert_eq!(
            inside(dest, Path::new("top/bin/java"), true),
            Some(PathBuf::from("/d/bin/java"))
        );
        assert_eq!(inside(dest, Path::new("top/"), true), None);
        assert_eq!(inside(dest, Path::new("../etc/passwd"), false), None);
        assert_eq!(inside(dest, Path::new("/etc/passwd"), false), None);
    }

    #[test]
    fn zip_modes_require_the_central_directory() {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, mode) in [("kit/build.sh", 0o755), ("kit/data.txt", 0o644)] {
            writer
                .start_file(
                    name,
                    zip::write::SimpleFileOptions::default().unix_permissions(mode),
                )
                .unwrap();
            writer.write_all(b"fixture").unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        let mut stream = bytes.as_slice();
        let local = zip::read::read_zipfile_from_stream(&mut stream)
            .unwrap()
            .unwrap();
        assert_eq!(local.unix_mode().unwrap_or(0) & 0o111, 0);
        drop(local);
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("fixture.zip");
        std::fs::write(&archive, &bytes).unwrap();
        let cancel = Cancel::default();
        for (name, stream) in [("stream", true), ("file", false)] {
            let dest = temp.path().join(name);
            if stream {
                unpack_stream(bytes.as_slice(), Kind::Zip, &dest, true, &cancel).unwrap();
            } else {
                unpack(&archive, Kind::Zip, &dest, true, &cancel).unwrap();
            }
            for path in ["build.sh", "data.txt"] {
                assert_eq!(std::fs::read(dest.join(path)).unwrap(), b"fixture");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(dest.join("build.sh"))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o755
                );
                assert_eq!(
                    std::fs::metadata(dest.join("data.txt"))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o644
                );
            }
        }
        let cancel = Cancel::default();
        cancel.cancel();
        assert_eq!(
            unpack_stream(
                bytes.as_slice(),
                Kind::Zip,
                &temp.path().join("cancel"),
                true,
                &cancel
            )
            .unwrap_err(),
            crate::plans::progress::CANCELLED
        );
        assert_eq!(
            unpack(
                &archive,
                Kind::Zip,
                &temp.path().join("cancel-file"),
                true,
                &cancel
            )
            .unwrap_err(),
            CANCELLED
        );
        let truncated = &bytes[..bytes.len() - 22];
        assert!(
            unpack_stream(
                truncated,
                Kind::Zip,
                &temp.path().join("truncated"),
                true,
                &Cancel::default()
            )
            .is_err()
        );
    }

    fn tar_gz() -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let data = b"hi";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "top/bin/tool", &data[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn a_stream_unpacks_without_its_top_folder() {
        let dir =
            std::env::temp_dir().join(format!("yog-installer-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        unpack_stream(&tar_gz()[..], Kind::TarGz, &dir, true, &Cancel::default()).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("bin/tool")).unwrap(), "hi");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

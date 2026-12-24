//! Unix sockets in folders somebody else can write to.

use std::io;
use std::path::Path;

use tokio::net::UnixStream;

/// Connects to the socket at `path`, and only to a socket that's right there. A function makes
/// its own socket in a folder it shares with floord, so it could put a link there instead and have
/// floord talk to one of the server's own sockets.
#[cfg(target_os = "linux")]
pub async fn connect(path: &Path) -> io::Result<UnixStream> {
    use std::os::fd::AsRawFd as _;

    use rustix::fs::{FileType, Mode, OFlags};

    // Held open: what's checked is what's connected to, whatever happens to the path meanwhile.
    let it = rustix::fs::open(
        path,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if FileType::from_raw_mode(rustix::fs::fstat(&it)?.st_mode) != FileType::Socket {
        return Err(io::Error::other(format!(
            "{} isn't a socket",
            path.display()
        )));
    }
    UnixStream::connect(format!("/proc/self/fd/{}", it.as_raw_fd())).await
}

/// Elsewhere only development runs functions: a check, without the guarantee.
#[cfg(not(target_os = "linux"))]
pub async fn connect(path: &Path) -> io::Result<UnixStream> {
    use std::os::unix::fs::FileTypeExt as _;

    if !std::fs::symlink_metadata(path)?.file_type().is_socket() {
        return Err(io::Error::other(format!(
            "{} isn't a socket",
            path.display()
        )));
    }
    UnixStream::connect(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connects_to_a_socket_and_not_through_a_link() {
        let dir = std::env::temp_dir().join(format!("floor-uds-{}", uuid::Uuid::now_v7().simple()));
        std::fs::create_dir(&dir).unwrap();
        let sock = dir.join("a.sock");
        let _listening = tokio::net::UnixListener::bind(&sock).unwrap();
        connect(&sock).await.unwrap();

        std::os::unix::fs::symlink(&sock, dir.join("link.sock")).unwrap();
        connect(&dir.join("link.sock")).await.unwrap_err();
        std::fs::write(dir.join("file.sock"), "").unwrap();
        connect(&dir.join("file.sock")).await.unwrap_err();
        let gone = connect(&dir.join("gone.sock")).await.unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

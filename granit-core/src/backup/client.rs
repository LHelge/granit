//! HTTP client for the backup backend (`granit-server`), and the
//! [`BackupApi`] seam the backup and restore flows talk to it through.
//!
//! Timeouts: every request has [`CONNECT_TIMEOUT`]. The API calls have the
//! overall [`REQUEST_TIMEOUT`]. The archive upload and download have none,
//! since an archive of up to 1 GiB on a slow link may take hours; each
//! fails instead once it has made no progress for [`STALL_TIMEOUT`]. For the
//! upload, progress is a piece of the file taken for sending, then the
//! answer; for the download, the answer, then each piece of the body
//! written to the file. reqwest has no such bound for a request body (its
//! `read_timeout` runs from the start of the request until the response
//! arrives, so it would cap the whole upload), hence one watchdog here for
//! both, [`TransferProgress`].

use std::collections::BTreeMap;
use std::fs::File;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use granit_api::{
    ApiErrorBody, BackupInfo, CreateBackupRequest, CreateBackupResponse, DownloadBackupResponse,
    ListBackupsResponse,
};
use granit_types::{BackupConfig, Secret};
use reqwest::header::CONTENT_LENGTH;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::time::Instant;
use uuid::Uuid;

use super::BackupError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Overall timeout of the API calls.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long an upload or download may go without progress. Generous: the
/// OS's send buffer takes the last megabytes of the archive at once, and on
/// a slow uplink draining them shows as no progress.
const STALL_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// The pieces the archive is read and sent in.
const UPLOAD_PIECE_LEN: usize = 64 * 1024;

/// The backup backend as the backup and restore flows (`super::run`) use
/// it: [`BackupApiClient`] in the app, an in-memory fake in tests.
pub(crate) trait BackupApi: Send + Sync {
    /// Announce a snapshot; the answer carries the signed upload URL.
    fn create_backup(
        &self,
        request: &CreateBackupRequest,
    ) -> impl Future<Output = Result<CreateBackupResponse, BackupError>> + Send;

    /// Upload the encrypted archive, the `len` bytes of `archive` from its
    /// current position, to a signed URL.
    fn upload(
        &self,
        signed_url: &str,
        headers: &BTreeMap<String, String>,
        archive: File,
        len: u64,
    ) -> impl Future<Output = Result<(), BackupError>> + Send;

    /// Have the backend verify the upload and mark the snapshot complete.
    fn complete_backup(
        &self,
        id: Uuid,
    ) -> impl Future<Output = Result<BackupInfo, BackupError>> + Send;

    /// Every snapshot of the API key, newest first.
    fn list_backups(&self) -> impl Future<Output = Result<Vec<BackupInfo>, BackupError>> + Send;

    /// Delete a snapshot (object and record).
    fn delete_backup(&self, id: Uuid) -> impl Future<Output = Result<(), BackupError>> + Send;

    /// A signed download URL for a complete snapshot.
    fn download_backup(
        &self,
        id: Uuid,
    ) -> impl Future<Output = Result<DownloadBackupResponse, BackupError>> + Send;

    /// Stream the encrypted archive at a signed URL into `out`, and
    /// flush it.
    fn download<W: AsyncWrite + Unpin + Send>(
        &self,
        signed_url: &str,
        out: &mut W,
    ) -> impl Future<Output = Result<(), BackupError>> + Send;
}

/// The backup backend over HTTP, built from a cave's (or a disaster
/// restore's) [`BackupConfig`].
pub(crate) struct BackupApiClient {
    base_url: String,
    api_key: Secret,
    /// The API calls, with an overall timeout.
    http: reqwest::Client,
    /// The archive upload and download, without one: see [`STALL_TIMEOUT`].
    transfer_http: reqwest::Client,
    stall_timeout: Duration,
}

impl TryFrom<&BackupConfig> for BackupApiClient {
    type Error = BackupError;

    /// Fails as [`BackupError::NotConfigured`] when the URL or the key is
    /// blank.
    fn try_from(config: &BackupConfig) -> Result<Self, Self::Error> {
        Self::new(&config.backend_url, &config.api_key)
    }
}

impl BackupApiClient {
    fn new(base_url: &str, api_key: &Secret) -> Result<Self, BackupError> {
        let base_url = base_url.trim().trim_end_matches('/').to_string();
        let api_key = Secret::from(api_key.expose().trim().to_string());
        if base_url.is_empty() || api_key.is_empty() {
            return Err(BackupError::NotConfigured);
        }
        let builder = || {
            reqwest::Client::builder()
                .user_agent("Granit/1.0")
                .connect_timeout(CONNECT_TIMEOUT)
        };
        let http = builder().timeout(REQUEST_TIMEOUT).build()?;
        let transfer_http = builder().build()?;
        Ok(Self {
            base_url,
            api_key,
            http,
            transfer_http,
            stall_timeout: STALL_TIMEOUT,
        })
    }

    async fn expect_success(response: reqwest::Response) -> Result<reqwest::Response, BackupError> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        // The backend answers with a uniform JSON error body; fall back to
        // the raw text for anything else in the path (e.g. a proxy page).
        let message = match response.json::<ApiErrorBody>().await {
            Ok(body) => body.message,
            Err(_) => status
                .canonical_reason()
                .unwrap_or("unexpected response")
                .to_string(),
        };
        Err(BackupError::Api {
            status: status.as_u16(),
            message,
        })
    }
}

impl BackupApi for BackupApiClient {
    async fn create_backup(
        &self,
        request: &CreateBackupRequest,
    ) -> Result<CreateBackupResponse, BackupError> {
        let response = self
            .http
            .post(format!("{}/api/v1/backups", self.base_url))
            .bearer_auth(self.api_key.expose())
            .json(request)
            .send()
            .await?;
        Ok(Self::expect_success(response).await?.json().await?)
    }

    async fn complete_backup(&self, id: Uuid) -> Result<BackupInfo, BackupError> {
        let response = self
            .http
            .post(format!("{}/api/v1/backups/{id}/complete", self.base_url))
            .bearer_auth(self.api_key.expose())
            .send()
            .await?;
        Ok(Self::expect_success(response).await?.json().await?)
    }

    async fn list_backups(&self) -> Result<Vec<BackupInfo>, BackupError> {
        let response = self
            .http
            .get(format!("{}/api/v1/backups", self.base_url))
            .bearer_auth(self.api_key.expose())
            .send()
            .await?;
        let listed: ListBackupsResponse = Self::expect_success(response).await?.json().await?;
        Ok(listed.backups)
    }

    async fn delete_backup(&self, id: Uuid) -> Result<(), BackupError> {
        let response = self
            .http
            .delete(format!("{}/api/v1/backups/{id}", self.base_url))
            .bearer_auth(self.api_key.expose())
            .send()
            .await?;
        Self::expect_success(response).await?;
        Ok(())
    }

    async fn download_backup(&self, id: Uuid) -> Result<DownloadBackupResponse, BackupError> {
        let response = self
            .http
            .get(format!("{}/api/v1/backups/{id}/download", self.base_url))
            .bearer_auth(self.api_key.expose())
            .send()
            .await?;
        Ok(Self::expect_success(response).await?.json().await?)
    }

    /// Like `upload`, a plain request with no auth header — the signature
    /// is in the URL. No overall timeout: it fails once it stalls (see the
    /// module docs).
    async fn download<W: AsyncWrite + Unpin + Send>(
        &self,
        signed_url: &str,
        out: &mut W,
    ) -> Result<(), BackupError> {
        let progress = TransferProgress::new();
        let transfer = async {
            let mut response = self.transfer_http.get(signed_url).send().await?;
            let status = response.status();
            if !status.is_success() {
                return Err(BackupError::Api {
                    status: status.as_u16(),
                    message: "the backup server refused the download".to_string(),
                });
            }
            progress.touch();
            while let Some(piece) = response.chunk().await? {
                out.write_all(&piece).await?;
                progress.touch();
            }
            out.flush().await?;
            Ok(())
        };
        // Dropping the request on a stall closes its connection.
        tokio::select! {
            done = transfer => done,
            () = progress.stalled_for(self.stall_timeout) => Err(BackupError::DownloadStalled),
        }
    }

    /// Deliberately a plain PUT with no auth header — the signature is in
    /// the URL. The file is streamed as the body, with its exact length, so
    /// that the server can refuse an oversized upload before reading it.
    /// No overall timeout: it fails once it stalls (see the module docs).
    async fn upload(
        &self,
        signed_url: &str,
        headers: &BTreeMap<String, String>,
        archive: File,
        len: u64,
    ) -> Result<(), BackupError> {
        let progress = Arc::new(TransferProgress::new());
        let body = reqwest::Body::wrap_stream(ArchiveBody {
            file: tokio::fs::File::from_std(archive),
            piece: vec![0; UPLOAD_PIECE_LEN].into_boxed_slice(),
            progress: progress.clone(),
        });
        let mut request = self
            .transfer_http
            .put(signed_url)
            .header(CONTENT_LENGTH, len)
            .body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        // Dropping the request on a stall closes its connection.
        let response = tokio::select! {
            response = request.send() => response?,
            () = progress.stalled_for(self.stall_timeout) => {
                return Err(BackupError::UploadStalled);
            }
        };
        let status = response.status();
        if !status.is_success() {
            return Err(BackupError::Api {
                status: status.as_u16(),
                message: "the backup server refused the upload".to_string(),
            });
        }
        Ok(())
    }
}

/// When an upload or download last made progress.
struct TransferProgress {
    started: Instant,
    /// Milliseconds from `started` to the last progress.
    last: AtomicU64,
}

impl TransferProgress {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            last: AtomicU64::new(0),
        }
    }

    /// Record progress now.
    fn touch(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        self.last.store(now, Ordering::Relaxed);
    }

    /// How long ago the last progress was.
    fn idle(&self) -> Duration {
        let last = Duration::from_millis(self.last.load(Ordering::Relaxed));
        self.started.elapsed().saturating_sub(last)
    }

    /// Resolves once there has been no progress for `limit`.
    async fn stalled_for(&self, limit: Duration) {
        loop {
            let idle = self.idle();
            if idle >= limit {
                return;
            }
            tokio::time::sleep(limit - idle).await;
        }
    }
}

/// The archive as an upload body: the file in pieces, each taken for
/// sending counting as progress.
struct ArchiveBody {
    file: tokio::fs::File,
    /// Read into, then copied out as the piece to send.
    piece: Box<[u8]>,
    progress: Arc<TransferProgress>,
}

impl futures::Stream for ArchiveBody {
    type Item = io::Result<Vec<u8>>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = &mut *self;
        let mut read = ReadBuf::new(&mut this.piece);
        match Pin::new(&mut this.file).poll_read(cx, &mut read) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(err)) => Poll::Ready(Some(Err(err))),
            Poll::Ready(Ok(())) if read.filled().is_empty() => Poll::Ready(None),
            Poll::Ready(Ok(())) => {
                this.progress.touch();
                Poll::Ready(Some(Ok(read.filled().to_vec())))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    /// A signed URL on a loopback listener that accepts the connection,
    /// reads the request and closes without answering, so the request
    /// fails with a reqwest error rather than a status.
    async fn hanging_up_url() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                drop(socket);
            }
        });
        format!(
            "http://{addr}/bucket/secret-object-path?X-Amz-Credential=AKIDSECRET&X-Amz-Signature=deadbeefsig"
        )
    }

    fn assert_no_url(err: &BackupError) {
        assert!(matches!(err, BackupError::Http(_)), "{err:?}");
        for text in [err.to_string(), format!("{err:?}")] {
            for leaked in ["X-Amz", "AKIDSECRET", "deadbeefsig", "secret-object-path"] {
                assert!(!text.contains(leaked), "error leaks {leaked}: {text}");
            }
        }
    }

    /// A file holding `bytes`, positioned at its start.
    fn file_with(bytes: &[u8]) -> File {
        use std::io::{Seek, Write};
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.rewind().unwrap();
        file
    }

    fn client() -> BackupApiClient {
        BackupApiClient::new("http://127.0.0.1:1", &"key".to_string().into()).unwrap()
    }

    #[tokio::test]
    async fn a_failed_upload_keeps_the_signed_url_out_of_the_error() {
        let url = hanging_up_url().await;
        let err = client()
            .upload(&url, &BTreeMap::new(), file_with(b"archive"), 7)
            .await
            .unwrap_err();
        assert_no_url(&err);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_upload_that_keeps_progressing_never_stalls() {
        let limit = Duration::from_secs(10);
        let progress = TransferProgress::new();
        let stalled = progress.stalled_for(limit);
        tokio::pin!(stalled);
        // A piece every 5 s, for far longer than the limit in all.
        for _ in 0..30 {
            tokio::select! {
                biased;
                () = &mut stalled => panic!("a progressing upload counted as stalled"),
                () = tokio::time::sleep(Duration::from_secs(5)) => progress.touch(),
            }
        }
        // Then nothing more: it stalls one limit after the last piece.
        let quiet_from = Instant::now();
        stalled.await;
        assert_eq!(quiet_from.elapsed(), limit);
    }

    /// A loopback URL that accepts a request and never reads it, holding
    /// the connection open.
    async fn never_reading_url() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        format!("http://{addr}/upload")
    }

    #[tokio::test]
    async fn an_upload_the_server_stops_reading_fails_as_stalled() {
        let mut client = client();
        client.stall_timeout = Duration::from_millis(300);
        // Far more than the loopback socket buffers take.
        let len = 64 * 1024 * 1024;
        let file = tempfile::tempfile().unwrap();
        file.set_len(len).unwrap();
        let err = client
            .upload(&never_reading_url().await, &BTreeMap::new(), file, len)
            .await
            .unwrap_err();
        assert!(matches!(err, BackupError::UploadStalled), "{err:?}");
    }

    /// A loopback URL that answers one request with 200 and hands over its
    /// head (lowercased) and body.
    async fn recording_url() -> (String, tokio::sync::oneshot::Receiver<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buf = [0u8; 64 * 1024];
            let head_end = loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "the request ended inside its head");
                received.extend_from_slice(&buf[..n]);
                if let Some(at) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
            };
            let head = String::from_utf8_lossy(&received[..head_end]).to_lowercase();
            let len: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .expect("a content-length header")
                .trim()
                .parse()
                .unwrap();
            let mut body = received[head_end..].to_vec();
            while body.len() < len {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0, "the body ended early");
                body.extend_from_slice(&buf[..n]);
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
                .await
                .unwrap();
            let _ = tx.send((head, body));
        });
        (format!("http://{addr}/upload"), rx)
    }

    #[tokio::test]
    async fn an_upload_streams_the_file_with_its_exact_length_and_headers() {
        let archive: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let (url, received) = recording_url().await;
        let headers = BTreeMap::from([("x-upload-test".to_string(), "yes".to_string())]);
        client()
            .upload(&url, &headers, file_with(&archive), archive.len() as u64)
            .await
            .unwrap();

        let (head, body) = received.await.unwrap();
        assert!(head.starts_with("put /upload "), "{head}");
        assert!(
            head.contains(&format!("content-length: {}\r\n", archive.len())),
            "{head}"
        );
        assert!(!head.contains("transfer-encoding"), "{head}");
        assert!(head.contains("x-upload-test: yes\r\n"), "{head}");
        assert!(!head.contains("authorization"), "{head}");
        assert_eq!(body, archive);
    }

    #[tokio::test]
    async fn a_failed_download_keeps_the_signed_url_out_of_the_error() {
        let url = hanging_up_url().await;
        let err = client().download(&url, &mut Vec::new()).await.unwrap_err();
        assert_no_url(&err);
    }

    /// A loopback URL that reads a request, answers 200 announcing `body`,
    /// sends its first `sent` bytes, then holds the connection open.
    async fn answering_url(body: Vec<u8>, sent: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len());
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body[..sent]).await.unwrap();
            // Held open until the client gives up.
            let _ = socket.read(&mut buf).await;
        });
        format!("http://{addr}/download")
    }

    #[tokio::test]
    async fn a_download_streams_the_body_into_the_writer() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let url = answering_url(body.clone(), body.len()).await;
        let mut out = Vec::new();
        client().download(&url, &mut out).await.unwrap();
        assert_eq!(out, body);
    }

    #[tokio::test]
    async fn a_download_the_server_stops_sending_fails_as_stalled() {
        let mut client = client();
        client.stall_timeout = Duration::from_millis(300);
        let body = vec![7u8; 100_000];
        let url = answering_url(body, 10_000).await;
        let mut out = Vec::new();
        let err = client.download(&url, &mut out).await.unwrap_err();
        assert!(matches!(err, BackupError::DownloadStalled), "{err:?}");
        assert_eq!(out.len(), 10_000, "what arrived was written");
    }

    #[tokio::test]
    async fn a_rejected_download_is_an_api_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            socket
                .write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        let mut out = Vec::new();
        let err = client()
            .download(&format!("http://{addr}/download"), &mut out)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BackupError::Api { status: 403, .. }),
            "{err:?}"
        );
        assert!(out.is_empty());
    }
}

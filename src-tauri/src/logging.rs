//! Tracing setup: a daily rolling file in the app log dir, with redaction.
//!
//! Every formatted line passes through [`redact`] before it is written, so a
//! token, secret, checksum or a URL with `access_token` never reaches the log
//! even if a caller formats one by mistake. Callers must still never log secrets.

use std::borrow::Cow;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Log file name prefix (`rustalgo.log.YYYY-MM-DD`).
pub const LOG_FILE_PREFIX: &str = "rustalgo.log";

/// Daily log files kept on disk.
pub const LOG_FILES_KEPT: usize = 14;

static GUARD: OnceLock<WorkerGuard> = OnceLock::new();

/// Keys whose values are always redacted.
const SENSITIVE_KEYS: [&str; 9] = [
    "access_token",
    "accessToken",
    "request_token",
    "api_secret",
    "apiSecret",
    "checksum",
    "enctoken",
    "public_token",
    "refresh_token",
];

const REDACTED: &str = "[redacted]";

/// Redacts sensitive values in one log line:
/// - `key=value`, `key: value`, `"key":"value"` for every key in `SENSITIVE_KEYS`,
///   also as Debug output of an `Option` (`key: Some("value")`) and as
///   Debug-escaped JSON (`\"key\":\"value\"`);
/// - `token <api_key>:<access_token>` (Authorization header value).
pub fn redact(line: &str) -> Cow<'_, str> {
    let needs = SENSITIVE_KEYS.iter().any(|k| line.contains(k)) || line.contains("token ");
    if !needs {
        return Cow::Borrowed(line);
    }
    let mut out = line.to_string();
    for key in SENSITIVE_KEYS {
        out = redact_key(&out, key);
    }
    out = redact_auth_header(&out);
    Cow::Owned(out)
}

fn is_value_end(c: char) -> bool {
    matches!(c, '&' | '"' | '\'' | ',' | ' ' | '}' | ')' | ']' | '\n' | '\r' | '\t')
}

fn redact_key(s: &str, key: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(key) {
        let (before, after_key_start) = rest.split_at(pos);
        out.push_str(before);
        out.push_str(key);
        let mut after = &after_key_start[key.len()..];
        // Accept separators: =, :, ": ", "\":\"", escaped quotes, etc.
        let sep_len = after
            .char_indices()
            .take_while(|(_, c)| matches!(c, '=' | ':' | '"' | '\'' | ' ' | '\\'))
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if sep_len == 0 || !after[..sep_len].contains(['=', ':']) {
            rest = after;
            continue;
        }
        out.push_str(&after[..sep_len]);
        after = &after[sep_len..];
        // Debug output of an Option: `Some("value")`.
        if let Some(inner) = after.strip_prefix("Some(") {
            out.push_str("Some(");
            let quotes = inner
                .char_indices()
                .take_while(|(_, c)| matches!(c, '"' | '\'' | '\\'))
                .map(|(i, c)| i + c.len_utf8())
                .last()
                .unwrap_or(0);
            out.push_str(&inner[..quotes]);
            after = &inner[quotes..];
        }
        let value_len = after.find(|c: char| is_value_end(c) || c == '\\').unwrap_or(after.len());
        if value_len > 0 {
            out.push_str(REDACTED);
        }
        rest = &after[value_len..];
    }
    out.push_str(rest);
    out
}

fn redact_auth_header(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("token ") {
        let (before, tail) = rest.split_at(pos + "token ".len());
        out.push_str(before);
        let value_len = tail.find(is_value_end).unwrap_or(tail.len());
        let value = &tail[..value_len];
        if value.contains(':') {
            out.push_str(REDACTED);
        } else {
            out.push_str(value);
        }
        rest = &tail[value_len..];
    }
    out.push_str(rest);
    out
}

/// Writer wrapper that redacts each formatted event.
#[derive(Clone)]
struct RedactingMakeWriter<M> {
    inner: M,
}

struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            let text = String::from_utf8_lossy(&self.buf);
            let clean = redact(&text);
            self.inner.write_all(clean.as_bytes())?;
            self.buf.clear();
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl<'a, M> MakeWriter<'a> for RedactingMakeWriter<M>
where
    M: MakeWriter<'a>,
{
    type Writer = RedactingWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter { inner: self.inner.make_writer(), buf: Vec::with_capacity(256) }
    }
}

/// Initialises tracing once: a daily rolling file in `log_dir` (and stderr in
/// debug builds). Level from `RUSTALGO_LOG` (default `info`).
pub fn init(log_dir: &Path) {
    if GUARD.get().is_some() {
        return;
    }
    let _ = std::fs::create_dir_all(log_dir);
    // Daily files, the last LOG_FILES_KEPT kept; older ones are deleted.
    let appender = match tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .max_log_files(LOG_FILES_KEPT)
        .build(log_dir)
    {
        Ok(a) => a,
        Err(_) => tracing_appender::rolling::daily(log_dir, LOG_FILE_PREFIX),
    };
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("RUSTALGO_LOG").unwrap_or_else(|_| EnvFilter::new("info"));

    let file_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_target(true)
        .with_writer(RedactingMakeWriter { inner: writer });

    let registry = tracing_subscriber::registry().with(filter).with(file_layer);
    let result = if cfg!(debug_assertions) {
        registry
            .with(tracing_subscriber::fmt::layer().with_writer(RedactingMakeWriter { inner: std::io::stderr }))
            .try_init()
    } else {
        registry.try_init()
    };
    if result.is_ok() {
        let _ = GUARD.set(guard);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_secrets() {
        let line = "GET wss://ws.kite.trade?api_key=abc&access_token=XYZ123 failed";
        let r = redact(line);
        assert!(!r.contains("XYZ123"), "{r}");
        assert!(r.contains("api_key=abc"));

        let r = redact(r#"body {"access_token":"SECRETTOKEN","user_id":"AB1234"}"#);
        assert!(!r.contains("SECRETTOKEN"), "{r}");
        assert!(r.contains("AB1234"));

        let r = redact("Authorization: token mykey:mytoken sent");
        assert!(!r.contains("mytoken"), "{r}");

        let r = redact("checksum=abcdef0123 request_token: reqtok");
        assert!(!r.contains("abcdef0123") && !r.contains("reqtok"), "{r}");

        assert_eq!(redact("plain line about tokens in general"), "plain line about tokens in general");
    }

    #[test]
    fn redacts_option_debug_and_escaped_json() {
        let r = redact(r#"args: SaveBrokerConfig { api_secret: Some("xyzSECRET"), redirect_url: "x" }"#);
        assert!(!r.contains("xyzSECRET"), "{r}");
        let r = redact(r#"body: "{\"access_token\":\"abcTOKEN\",\"user_id\":\"AB1\"}""#);
        assert!(!r.contains("abcTOKEN"), "{r}");
        assert!(r.contains("AB1"), "{r}");
    }

    #[test]
    fn broker_config_debug_hides_the_secret() {
        let a = crate::types::SaveBrokerConfig {
            api_key: Some("abcdefghij".into()),
            api_secret: Some("TOPSECRET".into()),
            redirect_url: "http://127.0.0.1:5000/zerodha/callback".into(),
            confirm_end_session: None,
        };
        let s = format!("{a:?}");
        assert!(!s.contains("TOPSECRET") && !s.contains("ghij"), "{s}");
        assert!(s.contains("\"set\""), "{s}");
    }
}

use regex::Regex;
use std::sync::LazyLock;

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
        r"\bsk-[A-Za-z0-9_-]{16,}",
        r"\bgsk_[A-Za-z0-9]{20,}",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\beyJ[\w-]+\.[\w-]+\.[\w-]+",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("valid secret pattern"))
    .collect()
});

static PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(password|passwd|pwd|token|secret|api[_-]?key)\s*[:=]\s*(\S+)")
        .expect("valid pair pattern")
});

#[derive(Debug, Clone, Default)]
pub struct Redacted {
    pub text: String,
    secrets: Vec<String>,
}

pub fn redact(input: &str) -> Redacted {
    let mut r = Redacted::default();
    r.text = r.redact_more(input);
    r
}

impl Redacted {
    /// Redacts another string with the same numbering, so a secret seen in the
    /// prompt and again in an answer gets one placeholder.
    pub fn redact_more(&mut self, input: &str) -> String {
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        for (priority, re) in PATTERNS.iter().enumerate() {
            for m in re.find_iter(input) {
                spans.push((m.start(), m.end(), priority));
            }
        }
        for c in PAIR.captures_iter(input) {
            let v = c.get(2).expect("group 2 always present");
            spans.push((v.start(), v.end(), PATTERNS.len()));
        }
        spans.sort_by_key(|&(start, _, priority)| (start, priority));

        let mut out = String::with_capacity(input.len());
        let mut cursor = 0;
        for (start, end, _) in spans {
            if start < cursor {
                continue;
            }
            out.push_str(&input[cursor..start]);
            out.push_str(&self.placeholder_for(&input[start..end]));
            cursor = end;
        }
        out.push_str(&input[cursor..]);
        out
    }

    pub fn restore(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (i, secret) in self.secrets.iter().enumerate() {
            out = out.replace(&placeholder(i + 1), secret);
        }
        out
    }

    pub fn count(&self) -> usize {
        self.secrets.len()
    }

    fn placeholder_for(&mut self, secret: &str) -> String {
        let n = match self.secrets.iter().position(|s| s == secret) {
            Some(i) => i + 1,
            None => {
                self.secrets.push(secret.to_string());
                self.secrets.len()
            }
        };
        placeholder(n)
    }
}

fn placeholder(n: usize) -> String {
    format!("[[SECRET_{n}]]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_openrouter_key() {
        let r = redact("my key is sk-or-v1-abc123def456ghi789jkl , use it");
        assert_eq!(r.text, "my key is [[SECRET_1]] , use it");
        assert_eq!(r.count(), 1);
    }

    #[test]
    fn same_secret_same_placeholder() {
        let r = redact("a ghp_AAAAAAAAAAAAAAAAAAAAAAAA b ghp_AAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(r.text, "a [[SECRET_1]] b [[SECRET_1]]");
    }

    #[test]
    fn redacts_value_of_password_pair_only() {
        let r = redact("db password=hunter2xyz ok");
        assert_eq!(r.text, "db password=[[SECRET_1]] ok");
    }

    #[test]
    fn round_trip_restores() {
        let src = "key gsk_ABCDEFGHIJKLMNOPQRSTUVWX1234 and AKIAABCDEFGHIJKLMNOP";
        let r = redact(src);
        assert!(!r.text.contains("gsk_"));
        assert_eq!(r.restore(&r.text), src);
    }

    #[test]
    fn multibyte_and_crlf_survive() {
        let src = "café 🚀\r\ntoken: sk-ant-api03-ZZZZZZZZZZZZZZZZZZZZ\r\nfin";
        let r = redact(src);
        assert_eq!(r.text, "café 🚀\r\ntoken: [[SECRET_1]]\r\nfin");
        assert_eq!(r.restore(&r.text), src);
    }

    #[test]
    fn nothing_to_redact_is_identity() {
        let r = redact("fix src/auth/login.rs where < should be <=");
        assert_eq!(r.text, "fix src/auth/login.rs where < should be <=");
        assert_eq!(r.count(), 0);
    }

    #[test]
    fn redacts_pem_block() {
        let src = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----";
        assert_eq!(redact(src).text, "[[SECRET_1]]");
    }
}

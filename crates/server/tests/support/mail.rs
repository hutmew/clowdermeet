//! A small mail server that keeps what it gets, on a port of 127.0.0.1. It never passes anything on.
//!
//! It needs nothing but tokio, so that the tests of the desktop app can have this file too. TLS for it is in
//! `certificates.rs`.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufStream};
use tokio::net::{TcpListener, TcpStream};

/// How it treats whoever sends a mail. What it says when it refuses one has the address in it, as real ones do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Manner {
    #[default]
    Polite,
    /// 535 for every login.
    RefusesLogin,
    /// 550 for every recipient.
    RefusesRecipient,
    /// 451 for every recipient.
    NotNow,
    /// Takes the connection and never says a word.
    SaysNothing,
    /// Takes the whole mail, keeps it, and never says that it has it.
    LeavesOpen,
}

/// A mail as a mail program reads it.
#[derive(Clone, Debug)]
pub struct Received {
    /// The address that a mail server would send it back to.
    pub from: String,
    pub to: String,
    /// Name and address, as the mail program shows them.
    pub sender: String,
    pub subject: String,
    pub text: String,
    /// What went over the wire, with `\n` at the end of each line.
    pub raw: String,
    /// How whoever sent it has introduced themselves.
    pub hello: String,
    /// The same number for two mails that came over one connection.
    pub connection: usize,
}

impl Received {
    /// The code in it, without the space.
    pub fn code(&self) -> Option<String> {
        code_in(&self.text)
    }
}

/// The code stands on a line of its own.
pub fn code_in(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let digits: String = line.split_whitespace().collect();
        let is_code = digits.len() == 8 && digits.bytes().all(|byte| byte.is_ascii_digit());
        is_code.then_some(digits)
    })
}

/// Somebody has logged in, or has tried to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub user: String,
    pub password: String,
    pub with_tls: bool,
}

#[derive(Default)]
struct Kept {
    manner: Mutex<Manner>,
    mails: Mutex<Vec<Received>>,
    logins: Mutex<Vec<Login>>,
    tries: AtomicUsize,
    connections: AtomicUsize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tls {
    Never,
    Offered,
    /// The client has asked for it. The greeting was before that.
    Begun,
    FromTheStart,
}

pub struct Receiver {
    pub port: u16,
    kept: Arc<Kept>,
}

impl Receiver {
    /// Without TLS, and it does not offer any.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self::serve(listener, |stream, kept: Arc<Kept>| async move {
            let _ = speak(stream, &kept, Tls::Never).await;
        })
    }

    /// `secure` puts TLS around a connection, from its start on. None if that does not work.
    pub async fn listen<S: AsyncRead + AsyncWrite + Unpin + Send + 'static, F>(
        listener: TcpListener,
        secure: impl Fn(TcpStream) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Option<S>> + Send + 'static,
    {
        let secure = Arc::new(secure);
        Self::serve(listener, move |stream, kept: Arc<Kept>| {
            let secure = secure.clone();
            async move {
                if let Some(stream) = secure(stream).await {
                    let _ = speak(stream, &kept, Tls::FromTheStart).await;
                }
            }
        })
    }

    /// The same, but only once the client has asked for it with STARTTLS.
    pub async fn listen_starttls<S: AsyncRead + AsyncWrite + Unpin + Send + 'static, F>(
        listener: TcpListener,
        secure: impl Fn(TcpStream) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Option<S>> + Send + 'static,
    {
        let secure = Arc::new(secure);
        Self::serve(listener, move |stream, kept: Arc<Kept>| {
            let secure = secure.clone();
            async move {
                let Ok(Some(stream)) = speak(stream, &kept, Tls::Offered).await else {
                    return;
                };
                if let Some(stream) = secure(stream).await {
                    let _ = speak(stream, &kept, Tls::Begun).await;
                }
            }
        })
    }

    /// Other programs on a computer ask each new port what it is. Whatever goes wrong with one connection is over with
    /// it.
    fn serve<F: Future<Output = ()> + Send + 'static>(
        listener: TcpListener,
        speak: impl Fn(TcpStream, Arc<Kept>) -> F + Send + 'static,
    ) -> Self {
        let port = listener.local_addr().unwrap().port();
        let kept = Arc::new(Kept::default());
        let shared = kept.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(speak(stream, shared.clone()));
            }
        });
        Self { port, kept }
    }

    pub fn set(&self, manner: Manner) {
        *self.kept.manner.lock().unwrap() = manner;
    }

    /// All mails so far, whoever they were for. Connections do not count.
    pub fn count(&self) -> usize {
        self.kept.mails.lock().unwrap().len()
    }

    /// How often somebody has named a recipient, whether they were taken or not.
    pub fn tries(&self) -> usize {
        self.kept.tries.load(SeqCst)
    }

    /// Everybody who has sent a user and a password, right or wrong.
    pub fn logins(&self) -> Vec<Login> {
        self.kept.logins.lock().unwrap().clone()
    }

    /// The mails to this address, the oldest first.
    pub fn to(&self, address: &str) -> Vec<Received> {
        let mails = self.kept.mails.lock().unwrap();
        let mails = mails.iter().filter(|mail| mail.to == address);
        mails.cloned().collect()
    }

    /// Waits until so many have come to this address, and gives the last of them.
    pub async fn wait_for(&self, address: &str, number: usize) -> Received {
        let asked = Instant::now();
        loop {
            if let Some(mail) = self.to(address).into_iter().nth(number - 1) {
                return mail;
            }
            assert!(asked.elapsed() < Duration::from_secs(10), "no such mail");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

type Problem = Box<dyn std::error::Error + Send + Sync>;

/// Gives the connection back if TLS begins on it now.
async fn speak<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    kept: &Kept,
    tls: Tls,
) -> Result<Option<S>, Problem> {
    let mut stream = BufStream::new(stream);
    let manner = *kept.manner.lock().unwrap();
    if manner == Manner::SaysNothing {
        return std::future::pending().await;
    }
    let connection = kept.connections.fetch_add(1, SeqCst);
    if tls != Tls::Begun {
        answer(&mut stream, "220 mail.test").await?;
    }
    let (mut hello, mut from, mut to) = (String::new(), String::new(), String::new());
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        let command = line.to_ascii_uppercase();
        let said = if command.starts_with("EHLO ") {
            hello = line[5..].to_owned();
            let offered = if tls == Tls::Offered {
                "250-STARTTLS\r\n"
            } else {
                ""
            };
            format!("250-mail.test\r\n{offered}250-8BITMIME\r\n250 AUTH PLAIN")
        } else if command == "STARTTLS" && tls == Tls::Offered {
            answer(&mut stream, "220 go on").await?;
            return Ok(Some(stream.into_inner()));
        } else if command.starts_with("AUTH PLAIN ") {
            let login = String::from_utf8(from_base64(&line[11..]).ok_or("this is no login")?)?;
            let parts: Vec<&str> = login.split('\0').collect();
            let [_, user, password] = parts[..] else {
                return Err("this is no login".into());
            };
            kept.logins.lock().unwrap().push(Login {
                user: user.to_owned(),
                password: password.to_owned(),
                with_tls: matches!(tls, Tls::Begun | Tls::FromTheStart),
            });
            match manner {
                Manner::RefusesLogin => format!("535 5.7.8 wrong password for {user}"),
                _ => "235 2.7.0 welcome".to_owned(),
            }
        } else if command.starts_with("MAIL FROM:") {
            from = between_brackets(line);
            "250 2.1.0 ok".to_owned()
        } else if command.starts_with("RCPT TO:") {
            kept.tries.fetch_add(1, SeqCst);
            to = between_brackets(line);
            match manner {
                Manner::RefusesRecipient => {
                    format!("550 5.1.1 <{to}>: nobody is here with this address")
                }
                Manner::NotNow => format!("451 4.7.1 <{to}>: try again later"),
                _ => "250 2.1.5 ok".to_owned(),
            }
        } else if command == "DATA" {
            answer(&mut stream, "354 go on").await?;
            let raw = read_mail(&mut stream).await?;
            let mail = read(raw).ok_or("this is no mail")?;
            kept.mails.lock().unwrap().push(Received {
                from: from.clone(),
                to: to.clone(),
                hello: hello.clone(),
                connection,
                ..mail
            });
            if manner == Manner::LeavesOpen {
                return std::future::pending().await;
            }
            format!("250 2.0.0 queued for {to}")
        } else if command == "QUIT" {
            answer(&mut stream, "221 bye").await?;
            return Ok(None);
        } else if command == "NOOP" || command == "RSET" {
            "250 ok".to_owned()
        } else {
            "500 what?".to_owned()
        };
        answer(&mut stream, &said).await?;
    }
}

async fn answer(stream: &mut (impl AsyncWrite + Unpin), said: &str) -> Result<(), Problem> {
    stream.write_all(format!("{said}\r\n").as_bytes()).await?;
    Ok(stream.flush().await?)
}

async fn read_mail(stream: &mut (impl AsyncBufReadExt + Unpin)) -> Result<String, Problem> {
    let mut raw = String::new();
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await? == 0 {
            return Err("it ends in the middle of a mail".into());
        }
        match line.trim_end_matches(['\r', '\n']) {
            "." => return Ok(raw),
            // SMTP doubles a dot at the beginning of a line.
            line => raw += &format!("{}\n", line.strip_prefix('.').unwrap_or(line)),
        }
    }
}

fn between_brackets(line: &str) -> String {
    let address = line
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'));
    address.map_or_else(String::new, |(address, _)| address.to_owned())
}

/// All that stands in the mail itself.
fn read(raw: String) -> Option<Received> {
    let (headers, body) = raw.split_once("\n\n")?;
    // A header goes on in the next line if that begins with a space.
    let headers = headers.replace("\n ", " ").replace("\n\t", " ");
    let header = |name: &str| {
        headers.lines().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            found
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    };
    let is_base64 = header("Content-Transfer-Encoding").as_deref() == Some("base64");
    let text = match is_base64 {
        true => String::from_utf8(from_base64(body)?)
            .ok()?
            .replace("\r\n", "\n"),
        false => body.to_owned(),
    };
    Some(Received {
        from: String::new(),
        to: String::new(),
        sender: from_words(&header("From")?)?,
        subject: from_words(&header("Subject")?)?,
        text,
        raw: raw.clone(),
        hello: String::new(),
        connection: 0,
    })
}

/// A header with other letters than those of ASCII comes in pieces such as `=?utf-8?b?…?=`. The space between two of
/// them does not count.
fn from_words(value: &str) -> Option<String> {
    let mut words = String::new();
    let mut after_piece = false;
    for word in value.split_whitespace() {
        let piece = word
            .strip_prefix("=?")
            .and_then(|word| word.strip_suffix("?="));
        let parts: Vec<&str> = piece
            .map(|piece| piece.split('?').collect())
            .unwrap_or_default();
        let is_piece = parts.len() == 3;
        if !words.is_empty() && !(after_piece && is_piece) {
            words.push(' ');
        }
        after_piece = is_piece;
        if let [charset, encoding, text] = parts[..] {
            let is_known =
                charset.eq_ignore_ascii_case("utf-8") && encoding.eq_ignore_ascii_case("b");
            words += &String::from_utf8(from_base64(text).filter(|_| is_known)?).ok()?;
        } else {
            words += word;
        }
    }
    Some(words)
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut bits, mut count) = (0_u32, 0);
    for letter in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xff_ffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

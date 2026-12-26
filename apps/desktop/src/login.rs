//! Logging in through the browser. The app has no field for a password: it opens a page, listens on this computer
//! for the browser to come back with a code, and gets a login of its own for it. Whoever has only seen the code or
//! the address of the page cannot use them, because the server also wants the verifier, which never leaves the app
//! before that.

use std::collections::VecDeque;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use clowdermeet_protocol::{AppLoginCode, AppLoginResponse, AppLoginVerifier, ErrorCode};
use reqwest::Url;
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, copy, sink};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::api::{Api, Failure};

/// How long the browser may take, from opening the page to coming back.
pub const TIME_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long the last page may take to get to the browser.
const LAST_PAGE: Duration = Duration::from_secs(1);
/// The first line of a request that brings a code is far shorter.
const LONGEST_LINE: usize = 8 * 1024;
const MOST_VISITORS: usize = 32;
/// How many codes the server is asked about at once.
const MOST_CODES: usize = 8;

/// Where the browser comes back to. Dropping it closes the port.
pub struct Listener {
    socket: TcpListener,
    port: u16,
    verifier: AppLoginVerifier,
}

impl Listener {
    /// On a port that the system picks.
    pub async fn open() -> io::Result<Self> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        Ok(Self {
            port: socket.local_addr()?.port(),
            socket,
            verifier: new_verifier(),
        })
    }

    /// The page on which the person allows it. What we tell it stands behind `#`, so it gets into no log.
    pub fn page(&self, pages: &Url) -> Url {
        let mut page = pages.clone();
        page.set_path("app-login");
        let challenge = challenge(&self.verifier);
        page.set_fragment(Some(&format!("port={}&challenge={challenge}", self.port)));
        page
    }

    /// Ends with a login, at the time limit, or if the server does not answer.
    pub async fn wait(self, api: Api, limit: Duration) -> Result<AppLoginResponse, Failure> {
        let Ok((browser, outcome)) = timeout(limit, self.receive(api)).await else {
            return Err(Failure::LoginTooLate);
        };
        let _ = timeout(LAST_PAGE, tell(browser, &outcome)).await;
        outcome
    }

    /// Returns also the browser that brought the code. It has no answer yet.
    async fn receive(self, api: Api) -> (TcpStream, Outcome) {
        let mut visitors = Visitors::default();
        // Nobody may take the place of these: the server takes a code only once.
        let mut codes = JoinSet::new();
        loop {
            tokio::select! {
                visitor = self.socket.accept(), if codes.len() < MOST_CODES => match visitor {
                    Ok((browser, _)) => visitors.let_in(receive_code(browser)),
                    Err(error) => {
                        tracing::warn!(%error, "the browser could not come back");
                        sleep(Duration::from_millis(100)).await;
                    }
                },
                Some(visit) = visitors.all.join_next() => {
                    if let Ok(Some((browser, code))) = visit {
                        let (api, verifier) = (api.clone(), self.verifier.clone());
                        codes.spawn(async move { (browser, api.finish_login(code, verifier).await) });
                    }
                }
                Some(asked) = codes.join_next() => match asked {
                    // Any page in the browser can send us a wrong code, and must not end the login with it.
                    Ok((browser, outcome)) if is_wrong_code(&outcome) => visitors.let_in(async move {
                        tell(browser, &outcome).await;
                        None
                    }),
                    Ok(ended) => return ended,
                    Err(error) => tracing::error!(%error, "asking about a code broke off"),
                }
            }
        }
    }
}

type Outcome = Result<AppLoginResponse, Failure>;

fn is_wrong_code(outcome: &Outcome) -> bool {
    matches!(outcome, Err(Failure::Refused(code))
        if !matches!(code, ErrorCode::Internal | ErrorCode::Unavailable))
}

/// Everybody who has not brought the right code. Browsers open connections ahead of time and then say nothing on
/// them, and any page can do that on purpose. So nobody waits for a place: whoever has been here longest goes.
#[derive(Default)]
struct Visitors {
    all: JoinSet<Option<(TcpStream, AppLoginCode)>>,
    oldest_first: VecDeque<AbortHandle>,
}

impl Visitors {
    fn let_in(
        &mut self,
        visit: impl Future<Output = Option<(TcpStream, AppLoginCode)>> + Send + 'static,
    ) {
        self.oldest_first.retain(|visit| !visit.is_finished());
        if self.oldest_first.len() == MOST_VISITORS
            && let Some(oldest) = self.oldest_first.pop_front()
        {
            oldest.abort();
        }
        self.oldest_first.push_back(self.all.spawn(visit));
    }
}

/// Answers whoever brings no code.
async fn receive_code(mut browser: TcpStream) -> Option<(TcpStream, AppLoginCode)> {
    let request = read_first_line(&mut browser).await?;
    let code = code_in(&request);
    if code.is_none() {
        respond(&mut browser, "404 Not Found", "").await;
    }
    Some((browser, code?))
}

async fn tell(mut browser: TcpStream, outcome: &Outcome) {
    let (status, text) = match outcome {
        Ok(_) => (
            "200 OK",
            "ログインしました。アプリに戻ってください。このページは閉じてかまいません。",
        ),
        Err(_) => (
            "400 Bad Request",
            "ログインできませんでした。アプリからもう一度お試しください。",
        ),
    };
    respond(&mut browser, status, &answer_page(text)).await;
}

/// Until the first line is there, or as much as we read at most. None if the browser hangs up. The headers can be
/// very long, because the browser sends the cookies of every program that has pages on this computer.
/// Nobody may log this: it has the code in it, and may have some of those cookies.
async fn read_first_line(browser: &mut TcpStream) -> Option<Vec<u8>> {
    let mut request = Vec::new();
    let mut browser = browser.take(LONGEST_LINE as u64);
    while first_line(&request).is_none() && request.len() < LONGEST_LINE {
        match browser.read_buf(&mut request).await {
            Ok(1..) => {}
            Ok(0) | Err(_) => return None,
        }
    }
    Some(request)
}

fn first_line(request: &[u8]) -> Option<&[u8]> {
    let end = request.windows(2).position(|end| end == b"\r\n")?;
    Some(&request[..end])
}

/// The code in `GET /?code=…`, and None for everything else.
fn code_in(request: &[u8]) -> Option<AppLoginCode> {
    let line = str::from_utf8(first_line(request)?).ok()?;
    let query = line.strip_prefix("GET /?")?.strip_suffix(" HTTP/1.1")?;
    let address = Url::parse(&format!("http://127.0.0.1/?{query}")).ok()?;
    let (_, code) = address.query_pairs().find(|(name, _)| name == "code")?;
    (!code.is_empty()).then(|| AppLoginCode(code.into_owned()))
}

/// Ends when the browser hangs up. Whether it still reads the answer makes no difference to us.
async fn respond(browser: &mut TcpStream, status: &str, page: &str) {
    let length = page.len();
    let response = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {length}\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\n\
         Referrer-Policy: no-referrer\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n\
         {page}"
    );
    let _ = browser.write_all(response.as_bytes()).await;
    let _ = browser.shutdown().await;
    // To close while something is unread would cut the connection off, and the answer with it.
    let _ = copy(browser, &mut sink()).await;
}

/// In the colours of `docs/design/palette.md`. The licence lets everybody who uses the app over a network have its
/// source, so the link is here as on every other page.
fn answer_page(text: &str) -> String {
    let source = env!("CARGO_PKG_REPOSITORY");
    format!(
        r#"<!doctype html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>clowdermeet</title>
<style>
:root {{ color-scheme: dark }}
body {{
  box-sizing: border-box; min-height: 100vh; margin: 0; padding: 24px;
  display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 24px;
  font: 14px/1.6 -apple-system, BlinkMacSystemFont, "Hiragino Sans", sans-serif;
  color: #f6f8fe; background: radial-gradient(ellipse at center, #1b3149, transparent 68%) #080f18;
}}
main {{
  max-width: 480px; padding: 30px 34px;
  border: 1px solid #cce2ff21; border-radius: 19px; background: #111e2ede; box-shadow: 0 12px 55px #0004;
}}
p {{ margin: 0 }}
a {{ color: #a6b5c6 }}
a:focus-visible {{ outline: 2px solid #ffba82; outline-offset: 3px }}
</style>
</head>
<body>
<main><p>{text}</p></main>
<a href="{source}">ソースコード</a>
</body>
</html>
"#
    )
}

fn new_verifier() -> AppLoginVerifier {
    // `rand::random` uses the thread's cryptographically secure generator.
    AppLoginVerifier(hex(&rand::random::<[u8; 32]>()))
}

/// What the server gets to see first: it can check the verifier with it, but not find it out.
pub fn challenge(verifier: &AppLoginVerifier) -> String {
    hex(&Sha256::digest(&verifier.0))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_the_hash_of_the_verifier() {
        // The first example of FIPS 180-2.
        assert_eq!(
            challenge(&AppLoginVerifier("abc".into())),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn every_verifier_is_another_one() {
        let AppLoginVerifier(one) = new_verifier();
        let AppLoginVerifier(other) = new_verifier();
        assert_ne!(one, other);
        for verifier in [one, other] {
            assert_eq!(verifier.len(), 64);
            assert!(verifier.bytes().all(|digit| digit.is_ascii_hexdigit()));
        }
    }

    #[test]
    fn only_a_request_for_our_page_has_a_code() {
        let code = |request: &str| code_in(request.as_bytes()).map(|code| code.0);
        let ask = |target| code(&format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"));
        assert_eq!(ask("/?code=abc").as_deref(), Some("abc"));
        assert_eq!(ask("/?a=1&code=a%2Bb").as_deref(), Some("a+b"));
        for other in [
            "/",
            "/?",
            "/?code=",
            "/?cod=abc",
            "/favicon.ico",
            "/x?code=abc",
            "//?code=abc",
        ] {
            assert_eq!(ask(other), None, "{other}");
        }
        assert_eq!(code("POST /?code=abc HTTP/1.1\r\n\r\n"), None);
        // The first line is enough, but it has to be whole.
        let unfinished = "GET /?code=abc HTTP/1.1\r\nHost: 127";
        assert_eq!(code(unfinished).as_deref(), Some("abc"));
        for part in ["GET /?code=abc HTTP/1.1\r", "GET /?code=ab", ""] {
            assert_eq!(code(part), None, "{part}");
        }
    }
}

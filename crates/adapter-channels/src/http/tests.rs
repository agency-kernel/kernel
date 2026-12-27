use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};

use super::*;

fn short(connect: u64, whole: u64) -> Client {
    limited(Limits {
        connect: Duration::from_millis(connect),
        whole: Duration::from_millis(whole),
    })
    .unwrap()
}

async fn post(c: &Client, port: u16) -> Result<(u16, usize), Failure> {
    let r = c.post(format!("http://127.0.0.1:{port}/send")).body("x");
    let sent = tokio::time::timeout(Duration::from_secs(10), send(r)).await;
    let answer = sent.expect("A SEND NEVER ENDS")?;
    Ok((answer.status.as_u16(), answer.body.len()))
}

/// Answers every connection with these bytes, and counts them.
async fn server(answer: String) -> (u16, Arc<Mutex<usize>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(0));
    let n = calls.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            *n.lock().unwrap() += 1;
            // The whole request, to its last byte: hanging up with some of it unread would cut the answer.
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\nx")
                && c.read_buf(&mut request).await.is_ok_and(|n| n > 0)
            {}
            let _ = c.write_all(answer.as_bytes()).await;
        }
    });
    (port, calls)
}

fn sized(length: usize, body: &str) -> String {
    format!("HTTP/1.1 400 Bad\r\ncontent-length: {length}\r\n\r\n{body}")
}

/// A connection that never opens carried nothing: the message goes again.
#[tokio::test]
async fn a_connection_that_hangs_sent_nothing() {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let full = socket.listen(1).unwrap();
    let at = full.local_addr().unwrap();
    // Its queue is full: the next one gets no answer at all.
    let mut queue = vec![];
    while let Ok(c) = tokio::time::timeout(Duration::from_millis(200), TcpStream::connect(at)).await
    {
        queue.push(c.unwrap());
    }
    assert_eq!(
        post(&short(300, 900), at.port()).await,
        Err(Failure::NotReached),
        "A MESSAGE THAT NEVER LEFT IS LOST"
    );
}

#[tokio::test]
async fn no_server_is_not_reached_and_a_server_that_goes_silent_is_no_answer() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    // It takes the connection and never says anything.
    assert_eq!(post(&short(300, 900), port).await, Err(Failure::NoAnswer));
    drop(l);
    assert_eq!(post(&short(300, 900), port).await, Err(Failure::NotReached));
    // It takes the request and hangs up.
    let (port, _) = server(String::new()).await;
    assert_eq!(
        post(&client().unwrap(), port).await,
        Err(Failure::NoAnswer),
        "A MESSAGE CUT ON ITS WAY WOULD BE SENT AGAIN"
    );
}

#[tokio::test]
async fn a_redirect_is_an_answer_and_is_not_followed() {
    let to = "HTTP/1.1 307 R\r\nlocation: /elsewhere\r\ncontent-length: 0\r\n\r\n";
    let (port, calls) = server(to.into()).await;
    let said = post(&client().unwrap(), port).await;
    assert_eq!(
        *calls.lock().unwrap(),
        1,
        "A KEY WENT WHERE A REDIRECT SAID"
    );
    assert_eq!(said, Ok((307, 0)));
}

/// A body that is cut, or too long to read, is no body: half a reason is none.
#[tokio::test]
async fn a_body_is_read_whole_or_not_at_all() {
    for (answer, want) in [
        (sized(4, "code"), 4),
        (sized(9, "code"), 0),
        (sized(ANSWER_MAX, &"x".repeat(ANSWER_MAX)), ANSWER_MAX),
        (sized(ANSWER_MAX + 1, &"x".repeat(ANSWER_MAX + 1)), 0),
    ] {
        let (port, _) = server(answer).await;
        let said = post(&client().unwrap(), port).await;
        assert_eq!(said, Ok((400, want)), "A PART OF AN ANSWER WAS READ");
    }
}

#[test]
fn a_status_that_says_enough() {
    for (status, want) in [
        (200, Some(Failure::NoAnswer)),
        (302, Some(Failure::NoAnswer)),
        (400, None),
        (401, None),
        (404, None),
        (408, Some(Failure::NoAnswer)),
        (425, Some(Failure::Busy)),
        (429, Some(Failure::Busy)),
        (500, Some(Failure::NoAnswer)),
        (503, Some(Failure::NoAnswer)),
        (504, Some(Failure::NoAnswer)),
    ] {
        let status = StatusCode::from_u16(status).unwrap();
        assert_eq!(unread(status), want, "WRONG MEANING OF THE STATUS {status}");
    }
}

/// Half of the default lease (`messaging.lease_seconds`) at most.
#[test]
fn the_limits_fit_a_lease() {
    assert!(LIMITS.connect < LIMITS.whole && LIMITS.whole <= Duration::from_secs(15));
}

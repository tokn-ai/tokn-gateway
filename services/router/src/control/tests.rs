use super::*;
use axum::body::Body;
use axum::http::request::Builder;
use axum::routing::{get, post};
use tower::ServiceExt;

const COMMANDS: &str = "/admin/control";
const LOCAL: &str = "127.0.0.1:4141";

fn router() -> Router {
  guard(
    Router::new()
      .route("/", get(|| async { "page" }))
      .route(COMMANDS, post(|| async { "data" })),
  )
}

fn local(builder: Builder) -> Builder {
  builder
    .extension("127.0.0.1:4141".parse::<SocketAddr>().unwrap())
    .extension(ConnectInfo("127.0.0.1:51784".parse::<SocketAddr>().unwrap()))
    .header("host", LOCAL)
}

async fn read(app: &Router, builder: Builder) -> Response {
  app.clone().oneshot(builder.body(Body::empty()).unwrap()).await.unwrap()
}

#[tokio::test]
async fn wildcard_listener_uses_the_accepted_socket_for_local_requests() {
  let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
  let port = listener.local_addr().unwrap().port();
  let (stop, stopped) = tokio::sync::oneshot::channel();
  let service = tokio::spawn(crate::server::serve_http(router(), listener, async {
    stopped.await.unwrap();
  }));
  let client = reqwest::Client::builder().no_proxy().build().unwrap();
  let url = format!("http://127.0.0.1:{port}/");
  let status = client.get(&url).send().await.unwrap();
  assert_eq!(status.status(), StatusCode::OK);
  let spoofed = client
    .get(&url)
    .header("host", format!("untrusted.test:{port}"))
    .send()
    .await
    .unwrap();
  assert_eq!(spoofed.status(), StatusCode::NOT_FOUND);
  stop.send(()).unwrap();
  service.await.unwrap().unwrap();
}

#[tokio::test]
async fn control_requires_local_socket_and_same_origin() {
  let app = router();
  for request in [
    local(Request::get("/")),
    local(Request::post(COMMANDS))
      .header("origin", "http://127.0.0.1:4141")
      .header("x-tokn-admin", "control"),
  ] {
    let response = read(&app, request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(response.headers()[header::CONTENT_SECURITY_POLICY]
      .to_str()
      .unwrap()
      .contains("frame-ancestors 'none'"));
    assert!(!response.headers().contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    assert_eq!(response.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
  }
  for (local, peer, host, status) in [
    (LOCAL, "127.0.0.1:1", "localhost:4141", 200),
    ("[::1]:4141", "[::1]:1", "[::1]:4141", 200),
    ("[::ffff:127.0.0.1]:4141", "[::ffff:127.0.0.1]:1", LOCAL, 200),
    (LOCAL, "10.0.0.25:1", LOCAL, 404),
    ("10.0.0.1:4141", "127.0.0.1:1", LOCAL, 404),
    ("0.0.0.0:4141", "127.0.0.1:1", LOCAL, 404),
    (LOCAL, "127.0.0.1:1", "localhost:4142", 404),
    (LOCAL, "127.0.0.1:1", "example.test:4141", 404),
  ] {
    let request = Request::get("/")
      .extension(local.parse::<SocketAddr>().unwrap())
      .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()))
      .header("host", host)
      .header("x-tokn-admin", "control");
    assert_eq!(read(&app, request).await.status(), status, "{local} {peer} {host}");
  }
  for request in [
    Request::get("/").header("host", LOCAL),
    local(Request::get("/")).header("host", "attacker.test"),
    local(Request::get("/")).header("forwarded", "for=127.0.0.1"),
    local(Request::get("/")).header("x-forwarded-for", "127.0.0.1"),
    local(Request::get("http://127.0.0.1:4141/")),
    local(Request::get("/")).header("origin", "null"),
    local(Request::get("/")).header("origin", "http://localhost:4141"),
    local(Request::get("/")).header("sec-fetch-site", "cross-site"),
    local(Request::options(COMMANDS)).header("origin", "https://other.test"),
    local(Request::post(COMMANDS)).header("origin", "http://127.0.0.1:9000"),
  ] {
    let response = read(&app, request.header("x-tokn-admin", "control")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!response.headers().contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
  }

  for request in [
    local(Request::post(COMMANDS)),
    local(Request::post(COMMANDS)).header("x-tokn-admin", "control"),
    local(Request::post(COMMANDS)).header("origin", "http://127.0.0.1:4141"),
    local(Request::post(COMMANDS))
      .header("origin", "http://127.0.0.1:4141")
      .header("x-tokn-admin", "reload"),
    local(Request::post(COMMANDS))
      .header("origin", "http://127.0.0.1:4141")
      .header("x-tokn-admin", "control")
      .header("x-tokn-admin", "control"),
  ] {
    assert_eq!(read(&app, request).await.status(), StatusCode::FORBIDDEN);
  }
}

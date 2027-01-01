//! Calls to other services over HTTP, with limits that `reqwest` does not have by itself.

use std::sync::LazyLock;
use std::time::Duration;

/// The library, so that a project does not add another version of it.
pub use reqwest;
use reqwest::Client;

/// The client for other services. Every call shares its connections, so cloning it or asking for it again costs nothing.
///
/// - 10 seconds to connect and 30 for the whole answer. Change the second one in a call with `.timeout(..)`.
/// - It does not follow redirects, because they could take your key to another place.
/// - A `404` or a `500` is an answer and not a failure: look at its status, or use `error_for_status`.
///
/// Give your service its address, so that a test can put there one of its own: `testing::serve`.
///
/// ```no_run
/// # async fn e() -> Result<(), stroma::client::reqwest::Error> {
/// let r = stroma::client::client().get("https://api.tienda.example/clima").bearer_auth("llave").send().await?.error_for_status()?;
/// let clima: stroma::serde_json::Value = r.json().await?;
/// # Ok(()) }
/// ```
pub fn client() -> Client {
    static SHARED: LazyLock<Client> = LazyLock::new(|| {
        Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("el sistema tiene certificados para el https")
    });
    SHARED.clone()
}

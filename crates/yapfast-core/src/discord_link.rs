//! Linking a Discord account by QR code or token before the chat backend starts or
//! while an existing account stays connected.

use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use yapfast_discord::{
    remote_auth::{self, Step, Stopped},
    service::LinkedSession,
    token,
};

use crate::runtime::{BackgroundRuntime, BackgroundTask};

/// How an account is linked.
pub enum How {
    /// By a code to scan.
    Code,
    /// With a token pasted.
    Token(String),
    /// With an email or phone number and a password.
    Password { login: String, password: String },
    /// With the code its two-factor authentication asked for.
    Mfa {
        ticket: yapfast_discord::sign_in::Ticket,
        method: yapfast_discord::mfa::Method,
        code: String,
    },
    /// Nothing yet: Discord texts the code.
    Text(yapfast_discord::sign_in::Ticket),
}

/// Window messages are cloneable. Only the chat actor takes the live connection.
#[derive(Clone)]
#[cfg_attr(test, derive(Default))]
pub struct Connection(Arc<Mutex<Option<LinkedSession>>>);

impl Connection {
    pub(crate) fn take(self) -> anyhow::Result<LinkedSession> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or_else(|| anyhow::anyhow!("Discord login was already used"))
    }
}

/// How linking goes, for [`crate::application::Application::linking`].
#[derive(Clone)]
pub enum Progress {
    /// The code to show, as the address it carries.
    Code(String),
    /// Someone scanned it, by their username, and confirms on their phone.
    Scanned(String),
    /// Discord wants a captcha solved, on the page at this address.
    Captcha(String),
    /// The phone confirmed. Wait for the account's first READY.
    Checking,
    /// The account is linked and its login saved.
    Linked(Connection),
    /// The code expired before anyone confirmed it.
    Expired,
    /// No keyring is running on this Linux desktop to keep the login in: the
    /// screen offers to keep it in a file ([`keep_login_in_file`]), and
    /// [`crate::application::KEYRING_GUIDE`].
    NoKeyring,
    Failed(String),
    /// Discord found something wrong with the name or the password.
    Refused(yapfast_discord::sign_in::Refused),
    /// The password was right, and a code has to go with it.
    Mfa(yapfast_discord::sign_in::Ticket),
}

/// Why the login couldn't be kept, or the link made. A locked keyring says
/// what to do in its own words.
fn failed(error: &anyhow::Error) -> Progress {
    if let Some(closed) = error.downcast_ref::<yapfast_discord::gateway::Closed>()
        && closed.is_final()
    {
        return Progress::Failed(if closed.code == 4004 {
            "Discord rejected this login. Try scanning a new code.".into()
        } else {
            "Discord refused the Gateway configuration. Check for a Gabbro update.".into()
        });
    }
    match error.downcast_ref::<token::KeyringTrouble>() {
        Some(token::KeyringTrouble::Missing) => Progress::NoKeyring,
        Some(locked) => Progress::Failed(locked.to_string()),
        None => Progress::Failed(format!("Gabbro couldn't link Discord: {error}")),
    }
}

/// Keeps the Discord logins in a file only the person's user reads from now
/// on, as they chose where linking said no keyring is running. If it can't,
/// the link that follows says there's no keyring again.
pub fn keep_login_in_file() {
    if let Err(error) = token::keep_in_file() {
        tracing::warn!(
            failure = ?yapfast_discord::api::request_failure(&error),
            "could not keep the Discord login in a file"
        );
    }
}

/// Where the Discord login is kept, as the settings say it. The interface
/// translates it where it shows it (`tr` there), since it is sent once.
pub fn login_storage() -> &'static str {
    if token::kept_in_file() {
        crate::i18n::later(
            "The Discord token is stored in a file on this computer that only your user can read.",
        )
    } else {
        crate::i18n::later("The Discord token is stored in the OS credential store.")
    }
}

/// Dropping the task cancels linking.
pub fn start(
    runtime: &BackgroundRuntime,
    how: How,
) -> (BackgroundTask<()>, UnboundedReceiver<Progress>) {
    let (sender, progress) = mpsc::unbounded_channel();
    let task = runtime.spawn(run(how, move |step| {
        let _ = sender.send(step);
    }));
    (task, progress)
}

/// Links an account, telling `progress` how it goes until it ends.
async fn run(how: How, progress: impl Fn(Progress)) {
    // Before a code shows: one confirmed starts a session on Discord that
    // would be lost with a login that can't be kept.
    if let Err(error) = token::check() {
        return progress(failed(&error));
    }
    use yapfast_discord::sign_in;
    let captcha = |page: &str| progress(Progress::Captcha(page.to_owned()));
    let linked = if let How::Token(pasted) = how {
        LinkedSession::confirm_pasted(&pasted).await
    } else if let How::Password { login, password } = how {
        match sign_in::sign_in(&login, &password, captcha).await {
            Ok(sign_in::Answer::In(login)) => {
                progress(Progress::Checking);
                LinkedSession::confirm_qr(login).await
            }
            Ok(sign_in::Answer::Mfa(ticket)) => return progress(Progress::Mfa(ticket)),
            Err(error) => {
                if let Some(refused) = sign_in::Refused::from_error(&error) {
                    return progress(Progress::Refused(refused));
                }
                Err(error)
            }
        }
    } else if let How::Text(ticket) = how {
        if let Err(error) = sign_in::text_code(&ticket).await {
            progress(Progress::Failed(error.to_string()));
        }
        return;
    } else if let How::Mfa {
        ticket,
        method,
        code,
    } = how
    {
        match sign_in::confirm(&ticket, method, &code, captcha).await {
            Ok(login) => {
                progress(Progress::Checking);
                LinkedSession::confirm_qr(login).await
            }
            Err(error) => Err(error),
        }
    } else {
        let login = remote_auth::link(|step| {
            progress(match step {
                Step::Code(address) => Progress::Code(address),
                Step::Scanned { name, .. } => Progress::Scanned(name),
                Step::Captcha(page) => Progress::Captcha(page),
            });
        })
        .await;
        match login {
            Ok(login) => {
                progress(Progress::Checking);
                LinkedSession::confirm_qr(login).await
            }
            Err(error) => Err(error),
        }
    };
    progress(match linked {
        Ok(session) => Progress::Linked(Connection(Arc::new(Mutex::new(Some(session))))),
        Err(error) => match error.downcast_ref::<Stopped>() {
            Some(Stopped::Expired) => Progress::Expired,
            Some(stopped) => Progress::Failed(stopped.to_string()),
            None => {
                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not link Discord");
                failed(&error)
            }
        },
    });
}

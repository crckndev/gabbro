//! Signing in with an email or phone number and a password, as the login page
//! of Discord's client does: `POST /auth/login` answers with the login, or
//! with a ticket that `POST /auth/mfa/{method}` trades for it with a code.
//! Discord may ask for a captcha before either. What was written is sent once
//! and kept nowhere.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{
    api::{Api, InvalidForm},
    captcha,
    mfa::Method,
};

/// What Discord answers a name and password.
pub enum Answer {
    /// The login.
    In(String),
    /// The account has two-factor authentication on.
    Mfa(Ticket),
}

/// What a code goes with.
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket {
    ticket: String,
    instance: Option<String>,
    /// The ways to confirm, in the order Discord's client lists them.
    pub methods: Vec<Method>,
}

impl std::fmt::Debug for Ticket {
    /// Without the ticket, which a log line could keep.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ticket")
            .field("methods", &self.methods)
            .finish_non_exhaustive()
    }
}

/// What's wrong with what was written, by its field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub login: Option<String>,
    pub password: Option<String>,
}

impl Refused {
    /// What Discord's refusal says of each field, if it's about them.
    pub fn from_error(error: &anyhow::Error) -> Option<Self> {
        let form = error.downcast_ref::<InvalidForm>()?;
        let words = |field| form.field(field).map(|(_, words)| words);
        let refused = Self {
            login: words("login").or_else(|| words("email")),
            password: words("password"),
        };
        (refused != Self::default()).then_some(refused)
    }
}

/// Signs in. `shown` hears the page of each captcha Discord asks for.
pub async fn sign_in(login: &str, password: &str, shown: impl FnMut(&str)) -> Result<Answer> {
    let api = Api::anonymous()?;
    api.learn_build_number().await;
    let body = json!({
        "login": login,
        "password": password,
        "undelete": false,
        "login_source": null,
        "gift_code_sku_id": null,
    });
    let answer = send(&api, "login", &body, shown).await?;
    if let Some(token) = answer["token"].as_str() {
        return Ok(Answer::In(token.to_owned()));
    }
    let ticket = answer["ticket"]
        .as_str()
        .context("Discord didn't hand over the login.")?;
    // The order Discord's client offers them in.
    let methods = [
        (Method::Webauthn, !answer["webauthn"].is_null()),
        (Method::Totp, answer["totp"].as_bool().unwrap_or(false)),
        (Method::Sms, answer["sms"].as_bool().unwrap_or(false)),
        (Method::Backup, answer["backup"].as_bool().unwrap_or(false)),
    ]
    .into_iter()
    .filter_map(|(method, offered)| offered.then_some(method))
    .collect();
    Ok(Answer::Mfa(Ticket {
        ticket: ticket.to_owned(),
        instance: answer["login_instance_id"].as_str().map(str::to_owned),
        methods,
    }))
}

/// Trades a ticket and a code for the login.
pub async fn confirm(
    ticket: &Ticket,
    method: Method,
    code: &str,
    shown: impl FnMut(&str),
) -> Result<String> {
    let api = Api::anonymous()?;
    // As people write them: "123 456".
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let body = json!({
        "code": code,
        "ticket": ticket.ticket,
        "login_source": null,
        "gift_code_sku_id": null,
        "login_instance_id": ticket.instance,
    });
    let answer = send(&api, &format!("mfa/{}", method.name()), &body, shown).await?;
    answer["token"]
        .as_str()
        .map(str::to_owned)
        .context("Discord didn't hand over the login.")
}

/// Has Discord text a code, and says the number it went to, mostly hidden.
pub async fn text_code(ticket: &Ticket) -> Result<String> {
    let body = json!({"ticket": ticket.ticket});
    let answer = Api::anonymous()?.sign_in("mfa/sms/send", &body, None).await?;
    Ok(answer["phone"].as_str().unwrap_or_default().to_owned())
}

async fn send(
    api: &Api,
    path: &str,
    body: &Value,
    shown: impl FnMut(&str),
) -> Result<Value> {
    captcha::solving(
        |solved| async move {
            let solved = solved.as_ref().map(|(captcha, solution)| (captcha, solution.as_str()));
            api.sign_in(path, body, solved).await
        },
        shown,
    )
    .await
}

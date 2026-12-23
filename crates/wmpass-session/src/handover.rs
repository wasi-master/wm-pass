//! Handing one entry to another device through two codes, which people scan or carry as text.
//! Nothing is sent from here, so every shell has it, browsers included.

use std::sync::Mutex;

use serde::Deserialize;
use serde_json::json;
use wmpass_core::crypto;
use wmpass_core::model::Entry;
use wmpass_lan::LanError;
use wmpass_lan::share::{self, ShareReceiver};

use crate::net::{failed, hex, parse, view};
use crate::service::{Reply, Service, SessionError};

/// The offer on screen and the token it goes by. A new one takes the place of the last.
static OFFER: Mutex<Option<(String, ShareReceiver)>> = Mutex::new(None);

fn offer<T>(run: impl FnOnce(&mut Option<(String, ShareReceiver)>) -> T) -> Result<T, SessionError> {
    let mut guard = OFFER.lock().map_err(|_| failed("busy", "try that again"))?;
    Ok(run(&mut guard))
}

fn share_error(error: LanError) -> SessionError {
    failed("lan", error.to_string())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ShareArgs {
    id: String,
    text: String,
    token: String,
}

/// Whether a call is part of a handover.
pub fn is_share_method(method: &str) -> bool {
    method.starts_with("share.")
}

/// One call of a handover.
pub fn call(service: &Mutex<Option<Service>>, method: &str, handle: u64, args: &str, now_ms: u64) -> Result<Reply, SessionError> {
    let with_service = |run: &mut dyn FnMut(&mut Service) -> Result<Reply, SessionError>| -> Result<Reply, SessionError> {
        let mut guard = service.lock().map_err(|_| failed("busy", "try that again"))?;
        let service = guard.as_mut().ok_or_else(|| failed("not_started", "the vault service has not started"))?;
        run(service)
    };
    match method {
        "share.offer" => {
            let receiver = ShareReceiver::new(now_ms).map_err(share_error)?;
            let text = receiver.offer_text();
            let token: [u8; 8] = crypto::random_array()?;
            let token = hex(&token);
            offer(|held| *held = Some((token.clone(), receiver)))?;
            Ok(view(json!({"token": token, "text": text})))
        }
        "share.seal" => {
            let a: ShareArgs = parse(args)?;
            with_service(&mut |service| {
                let sealed = service.with_vault(handle, |vault| {
                    let entry = vault.get(&a.id).ok_or_else(|| failed("invalid", "that entry is gone"))?;
                    share::seal_to_offer(&a.text, entry, now_ms).map_err(share_error)
                })??;
                Ok(view(json!({"text": sealed})))
            })
        }
        "share.open" => {
            let a: ShareArgs = parse(args)?;
            let (_, receiver) = offer(|held| held.take_if(|(token, _)| *token == a.token))?.ok_or_else(|| failed("invalid", "that offer has gone"))?;
            let entry = receiver.open(&a.text, now_ms).map_err(share_error)?;
            with_service(&mut |service| {
                let entry = entry.clone();
                let id = service.with_vault(handle, |vault| vault.add(Entry { id: String::new(), ..entry }, now_ms))??;
                service.touch(handle)?;
                Ok(view(json!({"id": id})))
            })
        }
        _ => Err(failed("invalid", format!("no such call: {method}"))),
    }
}

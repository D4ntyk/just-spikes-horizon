//! The durability of the spikes under the crosshair, as a line in Jade's own window.
//!
//! Jade for Horizon takes no lines from other mods, but it has one for the face looked at, which
//! says nothing about spikes. While they are looked at, that line says their durability instead.
use std::sync::Mutex;

use mod_api::*;

use crate::spikes;

/// Where Jade for Horizon draws its window.
const JADE: &str = "jade_horizon:overlay";
/// The words of its line for the face.
const LINE: &str = "jade_horizon.face";

/// What the line says now, when it is not Jade's own words.
static SAID: Mutex<Option<String>> = Mutex::new(None);

/// `words` is the game's "Durability: %s / %s".
fn durability(words: &str, left: u32, most: u32) -> String {
    words.replacen("%s", &left.to_string(), 1).replacen("%s", &most.to_string(), 1)
}

fn wanted(host: &dyn ClientHost) -> Option<String> {
    let Some(CrosshairTarget::Block { pos, state, .. }) = host.crosshair_target() else { return None };
    let (left, most) = spikes::durability(host, [pos.x, pos.y, pos.z], state)?;
    Some(durability(&host.translate("item.durability")?, left, most))
}

/// Before Jade draws: sets the line, or gives it back.
pub fn prepare(host: &dyn ClientHost, layer: &str) {
    if layer != JADE { return; }
    let wanted = wanted(host);
    let mut said = SAID.lock().unwrap_or_else(|broken| broken.into_inner());
    if *said == wanted { return; }
    match &wanted {
        Some(text) => { let _ = host.set_translations(&host.client_session().client_language().unwrap_or_else(|| "en_us".into()), &[(LINE.into(), text.clone())]); }
        None => { let _ = host.clear_translations(); }
    }
    *said = wanted;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_go_into_the_games_words() {
        assert_eq!(durability("Durability: %s / %s", 954, 1561), "Durability: 954 / 1561");
    }
}
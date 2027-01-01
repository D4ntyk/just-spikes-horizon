//! Spikes that hit whatever stands on them, as the sword of their material would.
use mod_api::*;

mod look;
mod spikes;

pub const ID: &str = "just_spikes";
/// The type of what every block of spikes remembers.
const ENTITY: &str = "just_spikes:spikes";
/// The materials, as the creative inventory orders them.
const MATERIALS: [&str; 7] = ["wooden", "stone", "copper", "iron", "golden", "diamond", "netherite"];

fn all() -> impl Iterator<Item = String> { MATERIALS.iter().map(|material| format!("{ID}:{material}_spikes")) }

pub fn is_spikes(block: &str) -> bool {
    block.strip_prefix(ID).and_then(|name| name.strip_prefix(':')?.strip_suffix("_spikes")).is_some_and(|material| MATERIALS.contains(&material))
}

#[derive(Default)]
pub struct JustSpikes;

#[mod_api::horizon_mod]
impl Hooks for JustSpikes {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let blocks: Vec<String> = all().collect();
        let entity = registrar.block_entity_type(ENTITY).blocks(&blocks.iter().map(String::as_str).collect::<Vec<_>>()).build();
        if let Err(error) = registrar.block_entity_part(&entity, spikes::Spikes) { eprintln!("{ID}: no block entity: {error:?}"); }
        for name in &blocks { let item = registrar.item_key(name); registrar.item_part(item, spikes::SpikesItem); }
    }

    fn server_started(&self, _: &mut dyn ServerHost, _: &mut ServerStartedEvent) { spikes::forget(); }

    fn level_tick_post(&self, side: HostSide<'_>, _: &mut LevelTickPostEvent) {
        if let HostSide::Server(host) = side { spikes::tick(host); }
    }

    fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow { look::prepare(host, event.layer); Flow::Continue }

    fn block_drops(&self, _: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        for drop in event.drops.iter_mut() { spikes::wear(&mut drop.stack); }
        Flow::Continue
    }

    /// Spikes hold what they hit; a push would throw it out of the farm.
    fn living_knockback(&self, _: &mut dyn LevelRandomHost, _: &mut LivingKnockbackEvent<'_>) -> Flow {
        if spikes::striking() { Flow::Cancel } else { Flow::Continue }
    }

    fn edit_creative_mode_tab_contents(&self, host: &dyn Host, event: &mut EditCreativeModeTabContentsEvent<'_>) {
        if event.tab.to_string() != "minecraft:combat" { return; }
        for name in all() {
            if let Some(item) = Identifier::parse(&name).ok().and_then(|id| host.item_key(&id)) { event.edits.push(CreativeTabEdit::Append { stack: ItemStack::of(item) }); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_is_spikes() {
        assert!(all().count() == 7 && all().all(|name| is_spikes(&name)));
        assert!(!["minecraft:iron_bars", "just_spikes:_spikes", "other:iron_spikes"].into_iter().any(is_spikes));
    }
}

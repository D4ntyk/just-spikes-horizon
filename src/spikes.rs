//! The spikes in the world. They keep the item they were placed from, and strike with it.
use std::{collections::HashMap, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

use mod_api::*;
use mod_api::item::item_stack::Component;

use crate::is_spikes;

const STACK: &str = "Spikes";
const SIGNAL: &str = "Signal";
/// Ticks between two blows, as long as a hurt mob cannot be hurt again.
const REST: i64 = 10;
/// Durability per point of experience, as Mending gives.
const REPAIR: u32 = 2;
/// Who strikes: a player without a connection, so kills give experience and rare drops.
const STRIKER: u128 = 0x6d6f_625f_7370_4b69_a6b5_5f73_7472_696b;

/// The wear of spikes on their way from the block to the item.
const WEAR: &str = "just_spikes_wear";

/// The wear as players are told of it.
const WORN: &str = "Worn";

/// The wear of the item the spikes were placed from.
fn worn(data: &Compound) -> i32 {
    let Some(Tag::Compound(stack)) = data.get(&STACK.into()) else { return 0 };
    let Some(Tag::Compound(components)) = stack.get(&"components".into()) else { return 0 };
    match components.get(&"minecraft:damage".into()) { Some(Tag::Int(damage)) => *damage, _ => 0 }
}

/// What is left of the spikes at `pos` and how much they had new, as the client knows it.
pub fn durability(host: &dyn ClientHost, pos: [i32; 3], state: BlockState) -> Option<(u32, u32)> {
    let id = state.block().id(host);
    if !is_spikes(&id) { return None; }
    let most = host.max_damage(host.item_key(&Identifier::parse(&id).ok()?)?)?;
    let data = host.block_entity(host.level(host.dimension())?, pos)?.data(host)?;
    let worn = match data.get(&WORN.into()) { Some(Tag::Int(worn)) => (*worn).max(0) as u32, _ => 0 };
    Some((most.saturating_sub(worn), most))
}

struct CustomData;
impl Component for CustomData {
    type Value = Compound;
    fn id(&self) -> &str { "minecraft:custom_data" }
    fn decode(&self, value: &Tag) -> Option<Compound> { match value { Tag::Compound(data) => Some(data.clone()), _ => None } }
    fn encode(&self, value: Compound) -> Tag { Tag::Compound(value) }
}

type Place = (String, [i32; 3]);

#[derive(Default)]
struct State {
    /// What touched which spikes in this tick.
    touched: HashMap<Place, Vec<u32>>,
    /// Until when spikes that struck rest.
    resting: HashMap<Place, i64>,
    /// Spikes whose comparators must look again.
    signals: Vec<Place>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static STRIKING: AtomicBool = AtomicBool::new(false);

fn with<R>(run: impl FnOnce(&mut State) -> R) -> R { run(STATE.lock().unwrap_or_else(|broken| broken.into_inner()).get_or_insert_default()) }

pub fn forget() { with(|state| *state = State::default()); }
pub fn striking() -> bool { STRIKING.load(Ordering::Relaxed) }

/// Set while the spikes strike, also when the blow panics.
struct Striking;
impl Striking { fn start() -> Self { STRIKING.store(true, Ordering::Relaxed); Self } }
impl Drop for Striking { fn drop(&mut self) { STRIKING.store(false, Ordering::Relaxed); } }

/// What works on spikes. Left out are, for one, Knockback, Sweeping Edge and Curse of Vanishing.
const USEFUL: [&str; 8] = ["sharpness", "smite", "bane_of_arthropods", "impaling", "fire_aspect", "looting", "unbreaking", "mending"];

fn useless(enchantment: &str) -> bool { enchantment.strip_prefix("minecraft:").is_some_and(|name| !USEFUL.contains(&name)) }

pub struct Spikes;
pub struct SpikesItem;

/// Like elytra, spikes stop one point before they would break.
fn blunt(damage: u32, max: u32) -> bool { damage + 1 >= max }

/// 0 for blunt spikes, 15 for new ones.
fn signal(damage: u32, max: u32) -> i32 {
    if blunt(damage, max) { return 0; }
    (1 + (max - damage) * 14 / max).min(15) as i32
}

/// The damage left after `experience`, and the experience left over.
fn mend(damage: u32, experience: u32) -> (u32, u32) {
    let used = damage.div_ceil(REPAIR).min(experience);
    (damage.saturating_sub(used * REPAIR), experience - used)
}

fn max(host: &dyn Host, stack: &ItemStack) -> u32 { host.max_damage(stack.item()).unwrap_or(1) }

fn read(host: &dyn Host, data: &Compound, state: BlockState) -> Option<ItemStack> {
    if let Some(Tag::Compound(saved)) = data.get(&STACK.into()) && let Some(stack) = ItemStack::from_nbt(host, saved) { return Some(stack); }
    // Placed by a command, so never told of an item.
    Identifier::parse(&state.block().id(host)).ok().and_then(|id| host.item_key(&id)).map(ItemStack::of)
}

fn write(host: &dyn Host, data: &mut Compound, stack: &ItemStack) {
    if let Some(saved) = stack.to_nbt(host) { data.insert(STACK.into(), Tag::Compound(saved)); }
    data.insert(SIGNAL.into(), Tag::Int(signal(stack.damage(), max(host, stack))));
}

/// Shows whether the spikes are blunt and whether redstone hides them.
fn show(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], state: BlockState, stack: &ItemStack) {
    let mut new = state;
    for (name, on) in [("blunt", blunt(stack.damage(), max(&*host, stack))), ("powered", level.has_neighbor_signal(&*host, pos))] {
        if let Ok(next) = new.with(&host.block_states(), name, if on { "true" } else { "false" }) { new = next; }
    }
    if new != state { let _ = level.set_block(host, pos, new, BlockUpdateFlags::CLIENTS); }
}

fn sharp(host: &dyn Host, state: BlockState) -> bool {
    ["blunt", "powered"].into_iter().all(|name| state.property(&host.block_states(), name) == Ok(Some("false")))
}

#[mod_api::horizon_part]
impl BlockPart for Spikes {
    fn state_for_placement(&self, level: &dyn LevelHost, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let wet = event.fluid.source && level.block_state_id("minecraft:water").and_then(|water| level.state_fluid_state(water)).is_some_and(|water| water.fluid == event.fluid.fluid);
        level.state_with_property(event.state, "waterlogged", if wet { "true" } else { "false" }).map(Some)
    }

    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut SetPlacedByEvent<'_>) {
        let (Some(stack), Some(entity)) = (event.stack, host.block_entity(event.level, event.pos)) else { return };
        let mut one = stack.clone();
        if one.set_count(1).is_err() { return; }
        let mut data = entity.data(&*host).unwrap_or_default();
        write(&*host, &mut data, &one);
        let _ = entity.replace_data(host, data);
        host.block_entity_sync(event.pos);
        show(host, event.level, event.pos, event.state, &one);
    }

    /// A click with sharper spikes puts them where blunt ones stand; the blunt ones come to the hand.
    fn use_item_on(&self, host: &mut dyn ServerHost, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> { swap(host, event.state, event.click) }

    fn entity_inside(&self, host: &mut dyn LevelRandomHost, event: &mut EntityInsideEvent<'_>) {
        if host.is_client_side() || matches!(event.kind, "minecraft:item" | "minecraft:experience_orb" | "minecraft:armor_stand") { return; }
        let place = (event.dimension.to_string(), [event.pos.x, event.pos.y, event.pos.z]);
        let id = event.entity as u32;
        with(|state| {
            let touched = state.touched.entry(place).or_default();
            if !touched.contains(&id) { touched.push(id); }
        });
    }

    fn has_analog_output(&self, _: &dyn LevelHost, event: &mut HasAnalogOutputEvent) { event.output = true; }
    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        event.output = level.block_entity_data_at([event.pos.x, event.pos.y, event.pos.z]).map_or(15, |data| match data.get(&SIGNAL.into()) { Some(Tag::Int(value)) => *value, _ => 15 });
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for Spikes {
    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) { event.ticks = true; }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        *event.reply = BlockEntityTickReply::Unchanged;
        let Some(level) = host.level(host.dimension()) else { return };
        if (level.game_time(&*host).unwrap_or(0) + i64::from(event.pos[0])) % 4 != 0 { return; }
        let Some(state) = level.block_state(&*host, event.pos) else { return };
        let Some(mut stack) = read(&*host, &event.entity.nbt, state) else { return };
        if stack.is_damaged() && stack.enchantments().iter().any(|(name, _)| name == "minecraft:mending") {
            let before = stack.damage();
            absorb(host, level, event.pos, &mut stack);
            if stack.damage() != before {
                write(&*host, &mut event.entity.nbt, &stack);
                *event.reply = BlockEntityTickReply::Changed;
                host.block_entity_sync(event.pos);
                // In their own tick the spikes cannot be asked, so comparators look again after it.
                with(|state| state.signals.push((host.dimension().to_owned(), event.pos)));
            }
        }
        show(host, level, event.pos, state, &stack);
    }

    /// All that players are told: the wear, for the line in Jade.
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut told = Compound::default();
        told.insert(WORN.into(), Tag::Int(worn(&event.entity.nbt)));
        Some(told)
    }

    /// Dug up or blown up, the spikes keep their enchantments and wear.
    fn block_entity_collect_components(&self, event: &mut BlockEntityCollectComponentsEvent<'_>) -> Option<Compound> {
        let Some(Tag::Compound(saved)) = event.entity.nbt.get(&STACK.into()) else { return None };
        let Some(Tag::Compound(components)) = saved.get(&"components".into()) else { return None };
        let mut components = components.clone();
        // The game copies wear from a loot table to where it never looks for it, so it travels apart.
        if let Some(wear) = components.remove(&"minecraft:damage".into()) {
            let mut custom = match components.remove(&CustomData.id().into()) { Some(Tag::Compound(custom)) => custom, _ => Compound::default() };
            custom.insert(WEAR.into(), wear);
            components.insert(CustomData.id().into(), Tag::Compound(custom));
        }
        Some(components)
    }
}

#[mod_api::horizon_part]
impl ItemPart for SpikesItem {
    /// Of the game's own enchantments, only those that do something for spikes.
    fn supports_enchantment(&self, _: &dyn Host, event: &mut SupportsEnchantmentEvent<'_>) -> Option<bool> {
        useless(event.enchantment).then_some(false)
    }
}

/// Gives dropped spikes the wear that came along with them.
pub fn wear(stack: &mut ItemStack) {
    let Some(mut custom) = stack.get(&CustomData) else { return };
    let Some(Tag::Int(wear)) = custom.remove(&WEAR.into()) else { return };
    if custom.is_empty() { stack.remove(&CustomData); } else if stack.set(&CustomData, custom).is_err() { return; }
    stack.set_damage(wear.max(0) as u32);
}

fn swap(host: &mut dyn ServerHost, state: BlockState, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let fresh = click.stack?;
    let name = fresh.item().id(&*host);
    if !is_spikes(&name) || blunt(fresh.damage(), max(&*host, fresh)) { return None; }
    let player = host.player(click.player)?;
    if player.may_build(&*host) != Some(true) { return None; }
    let level = player.level(&*host)?;
    let old = read(&*host, &host.block_entity(level, click.pos)?.data(&*host)?, state)?;
    if !blunt(old.damage(), max(&*host, &old)) { return None; }
    let living = host.living(player.entity())?;
    let mut new = host.block_state_id(&name)?;
    if let Ok(Some(wet)) = state.property(&host.block_states(), "waterlogged") { new = new.with(&host.block_states(), "waterlogged", wet).unwrap_or(new); }
    if new.block() != state.block() && level.set_block(host, click.pos, new, BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS) != Ok(true) { return None; }
    let entity = host.block_entity(level, click.pos)?;
    let mut data = entity.data(&*host).unwrap_or_default();
    write(&*host, &mut data, fresh);
    let _ = entity.replace_data(host, data);
    host.block_entity_sync(click.pos);
    let now = level.block_state(&*host, click.pos)?;
    show(host, level, click.pos, now, fresh);
    tell(host, level, click.pos);
    let _ = living.set_hand_item(host, click.hand, Some(old));
    level.play_sound(host, "minecraft:item.armor.equip_iron", click.pos.map(|at| f64::from(at) + 0.5), SoundSource::Blocks, 1.0, 1.0);
    Some(InteractionResult::SuccessServer)
}

/// Repairs `stack` with the experience lying on the spikes. What is too much stays there.
fn absorb(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], stack: &mut ItemStack) {
    let low = pos.map(f64::from);
    let dimension = host.dimension().to_owned();
    for orb in host.experience_orbs(&dimension, low, [low[0] + 1.0, low[1] + 1.5, low[2] + 1.0]) {
        if stack.damage() == 0 { return; }
        let worth = (orb.value.max(0) as u32).saturating_mul(orb.count as u32);
        if worth == 0 || !host.entity(orb.id).is_some_and(|entity| entity.discard(host)) { continue; }
        let (damage, left) = mend(stack.damage(), worth);
        stack.set_damage(damage);
        if left > 0 { level.award_experience(host, low[0] + 0.5, low[1] + 0.8, low[2] + 0.5, left); }
    }
}

pub fn tick(host: &mut dyn ServerHost) {
    let dimension = host.dimension().to_owned();
    let Some(level) = host.level(&dimension) else { return };
    let Some(time) = level.game_time(&*host) else { return };
    let (signals, touched) = with(|state| {
        if time % 200 == 0 { state.resting.retain(|(place, _), until| *place != dimension || (time..=time + REST).contains(until)); }
        let resting = &state.resting;
        (
            state.signals.extract_if(.., |(place, _)| *place == dimension).collect::<Vec<_>>(),
            // A clock set back must not leave the spikes resting.
            state.touched.extract_if(|(place, _), _| *place == dimension).filter(|(place, _)| resting.get(place).is_none_or(|until| *until <= time || *until > time + REST)).collect::<Vec<_>>(),
        )
    });
    for (_, pos) in signals { tell(host, level, pos); }
    for ((_, pos), touching) in touched {
        if strike(host, level, pos, &touching) { with(|state| state.resting.insert((dimension.clone(), pos), time + REST)); }
    }
}

fn tell(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
    if let Some(block) = level.block_state(&*host, pos) { let _ = level.update_neighbors(host, pos, block, NeighbourUpdate::OutputSignal); }
}

/// Whether the spikes may hurt this one: something alive, and no player who sneaks or cannot be hurt.
fn prey(host: &mut dyn ServerHost, entity: EntityRef) -> bool {
    if entity.is_alive(&*host) != Some(true) || host.living(entity).is_none() { return false; }
    entity.uuid(host).and_then(|uuid| host.player(uuid)).is_none_or(|player| player.is_creative(&*host) != Some(true) && player.is_spectator(&*host) != Some(true) && entity.is_shift_key_down(&*host) != Some(true))
}

/// One blow at all that stand on the spikes. False when there was nobody to hit.
fn strike(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], touching: &[u32]) -> bool {
    let Some(state) = level.block_state(&*host, pos).filter(|state| is_spikes(&state.block().id(&*host)) && sharp(&*host, *state)) else { return false };
    let targets: Vec<EntityRef> = touching.iter().filter_map(|id| host.entity(*id)).collect();
    let targets: Vec<EntityRef> = targets.into_iter().filter(|entity| prey(host, *entity)).collect();
    if targets.is_empty() { return false; }
    let Some(entity) = host.block_entity(level, pos) else { return false };
    let Some(mut data) = entity.data(&*host) else { return false };
    let Some(mut stack) = read(&*host, &data, state) else { return false };
    let Some(striker) = host.fake_player(level, STRIKER, "Spikes") else { return false };
    let most = max(&*host, &stack);
    let before = stack.damage();
    let eye = [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 0.9, f64::from(pos[2]) + 0.5];
    for target in targets {
        if blunt(stack.damage(), most) { break; }
        let setup = PlayerActionSetup::new(Some(stack.clone()), eye, 0.0, -90.0, false);
        let blow = { let _striking = Striking::start(); striker.perform_action_scoped(host, PlayerAction::Attack { target }, setup) };
        // Should a mod wear them out at once, blunt spikes are left, not none.
        if let Ok(blow) = blow { match blow.held { Some(held) => stack = held, None => stack.set_damage(most.saturating_sub(1)) } }
    }
    if stack.damage() != before {
        write(&*host, &mut data, &stack);
        let _ = entity.replace_data(host, data);
        host.block_entity_sync(pos);
        show(host, level, pos, state, &stack);
        tell(host, level, pos);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spikes_go_blunt_before_they_break() {
        assert_eq!([blunt(0, 59), blunt(57, 59), blunt(58, 59), blunt(59, 59)], [false, false, true, true]);
    }

    #[test]
    fn the_signal_falls_with_wear_and_is_gone_only_when_blunt() {
        assert_eq!([signal(0, 59), signal(30, 59), signal(57, 59), signal(58, 59)], [15, 7, 1, 0]);
        assert!((0..2031).all(|damage| (signal(damage, 2031) == 0) == blunt(damage, 2031)));
    }

    #[test]
    fn the_wear_is_read_from_the_item() {
        let mut components = Compound::default();
        components.insert("minecraft:damage".into(), Tag::Int(100));
        let mut stack = Compound::default();
        stack.insert("components".into(), Tag::Compound(components));
        let mut data = Compound::default();
        assert_eq!(worn(&data), 0);
        data.insert(STACK.into(), Tag::Compound(stack));
        assert_eq!(worn(&data), 100);
    }

    #[test]
    fn useless_enchantments_stay_off() {
        assert!(["minecraft:knockback", "minecraft:sweeping_edge", "minecraft:vanishing_curse", "minecraft:power"].into_iter().all(useless));
        assert!(!["minecraft:looting", "minecraft:mending", "other:venom"].into_iter().any(useless));
    }

    #[test]
    fn mending_wastes_nothing() {
        assert_eq!([mend(10, 5), mend(10, 3), mend(3, 5), mend(0, 7)], [(0, 0), (4, 0), (0, 3), (0, 7)]);
    }
}

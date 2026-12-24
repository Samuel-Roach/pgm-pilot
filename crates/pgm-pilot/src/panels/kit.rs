//! The kit editor: a kit's items laid out as a player's inventory. Select a
//! slot, then choose what goes in it; drag an item to move it.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{Animation, AnimationExt, AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px};
use pgm_xml::edit::{append_child, remove_attr, set_attr};
use pgm_xml::pgm::Namespace;
use pgm_xml::schema;

use super::modules::{Row, resolve};
use crate::icons::icon;
use crate::motion;
use crate::theme::{self, R, color, rgb3};
use crate::viewport::Tooltip;
use crate::workspace::Workspace;

pub const SLOT: f32 = 44.;
const GAP: f32 = 4.;
const STEP: f32 = SLOT + GAP;
/// The space between the armour column and the inventory, and above the hotbar.
const SPLIT: f32 = 14.;
const GRID_W: f32 = STEP + SPLIT + 9. * STEP - GAP;
const GRID_H: f32 = 3. * STEP + SPLIT + SLOT;
const ARMOR: [&str; 4] = ["helmet", "chestplate", "leggings", "boots"];
const MAX_STACK: i64 = 64;

/// An item moving between slots after a drop, drawn along an arc.
pub struct Flight {
    pub kit: String,
    pub from: String,
    pub to: String,
    pub material: String,
    pub dye: Option<[u8; 3]>,
    pub seq: u64,
}

#[derive(Clone)]
pub struct SlotDrag {
    kit: String,
    key: String,
    path: String,
    material: String,
    dye: Option<[u8; 3]>,
}

struct DragTile(String, Option<[u8; 3]>);

impl Render for DragTile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(SLOT)).rounded(px(R)).bg(color(theme::RAISED_2)).shadow_lg().flex().items_center().justify_center().child(glyph(&self.0, SLOT, self.1))
    }
}

/// One item of a kit, wherever it sits.
pub struct Item {
    pub path: String,
    /// `helmet`, `item`…
    pub name: String,
    pub key: String,
    /// It has no slot: PGM puts it in the first free one.
    pub auto: bool,
    pub material: String,
    pub amount: i64,
    pub attrs: Vec<(String, String)>,
}

impl Item {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn on(&self, k: &str) -> bool {
        self.attr(k).is_some_and(|v| v.trim() == "true")
    }
    /// The leather colour: `color` as hex, else the first team's colour when team-coloured.
    fn dye(&self, teams: &[[u8; 3]]) -> Option<[u8; 3]> {
        let hex = self.attr("color").map(|c| c.trim().trim_start_matches('#').to_string()).filter(|c| c.len() == 6);
        if let Some(v) = hex.and_then(|h| u32::from_str_radix(&h, 16).ok()) {
            return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
        }
        if self.on("team-color") { teams.first().copied() } else { None }
    }
}

/// A slot attribute as a key in the grid: `0`–`35` or an armour piece.
fn slot_key(v: &str) -> Option<String> {
    let v = v.trim();
    let v = v.strip_prefix("slot.").unwrap_or(v);
    if let Ok(n) = v.parse::<u32>() {
        return (n <= 35).then(|| n.to_string());
    }
    if let Some(r) = v.strip_prefix("hotbar.") {
        return r.parse::<u32>().ok().filter(|n| *n <= 8).map(|n| n.to_string());
    }
    if let Some(r) = v.strip_prefix("inventory.") {
        return r.parse::<u32>().ok().filter(|n| *n <= 26).map(|n| (n + 9).to_string());
    }
    match v {
        "armor.head" => Some("helmet".into()),
        "armor.chest" => Some("chestplate".into()),
        "armor.legs" => Some("leggings".into()),
        "armor.feet" => Some("boots".into()),
        _ => None,
    }
}

/// The items of a kit placed in slots, and the children that aren't items.
pub fn items(kit: &Row) -> (Vec<Item>, Vec<usize>) {
    let mut placed: Vec<Item> = Vec::new();
    let mut auto = Vec::new();
    let mut rest = Vec::new();
    for (i, c) in kit.children.iter().enumerate() {
        let is_armor = ARMOR.contains(&c.name.as_str());
        if !is_armor && c.name != "item" {
            rest.push(i);
            continue;
        }
        let attr = |k: &str| c.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        let mut item = Item {
            path: c.path.clone(),
            name: c.name.clone(),
            key: String::new(),
            auto: false,
            material: attr("material").unwrap_or_default(),
            amount: attr("amount").and_then(|a| a.trim().parse().ok()).unwrap_or(1),
            attrs: c.attrs.clone(),
        };
        let key = if is_armor { Some(c.name.clone()) } else { attr("slot").and_then(|s| slot_key(&s)) };
        match key {
            Some(k) if !placed.iter().any(|p| p.key == k) => {
                item.key = k;
                placed.push(item);
            }
            // A slot we can't show (such as an off-hand) or a clash: keep it in the list.
            _ if !is_armor && attr("slot").is_none() => auto.push(item),
            _ => rest.push(i),
        }
    }
    for mut it in auto {
        if let Some(k) = (0..36).map(|n| n.to_string()).find(|k| !placed.iter().any(|o| &o.key == k)) {
            it.key = k;
            it.auto = true;
            placed.push(it);
        }
    }
    (placed, rest)
}

fn slot_pos(key: &str) -> Option<(f32, f32)> {
    if let Some(i) = ARMOR.iter().position(|a| *a == key) {
        return Some((0., if i == 3 { 3. * STEP + SPLIT } else { i as f32 * STEP }));
    }
    let n: u32 = key.parse().ok()?;
    let x0 = STEP + SPLIT;
    match n {
        0..=8 => Some((x0 + n as f32 * STEP, 3. * STEP + SPLIT)),
        9..=35 => {
            let k = n - 9;
            Some((x0 + (k % 9) as f32 * STEP, (k / 9) as f32 * STEP))
        }
        _ => None,
    }
}

fn slot_name(key: &str) -> String {
    match key.parse::<u32>() {
        Ok(n @ 0..=8) => format!("Hotbar {}", n + 1),
        Ok(n) => format!("Inventory row {}, column {}", (n - 9) / 9 + 1, (n - 9) % 9 + 1),
        Err(_) => {
            let mut s = key.to_string();
            s[..1].make_ascii_uppercase();
            s
        }
    }
}

fn norm(material: &str) -> String {
    material.trim().to_ascii_lowercase().replace('_', " ").trim_start_matches("minecraft:").to_string()
}

/// Which outline icon stands for a material.
pub fn kind(material: &str) -> &'static str {
    let m = norm(material);
    let has = |s: &str| m.contains(s);
    if has("sword") {
        "i-sword"
    } else if has("bow") && !has("bowl") {
        "i-bow"
    } else if has("pickaxe") {
        "i-pick"
    } else if m.ends_with("axe") {
        "i-axe"
    } else if has("spade") || has("shovel") {
        "i-shovel"
    } else if has("arrow") {
        "i-arrow"
    } else if has("helmet") || has("cap") {
        "i-helmet"
    } else if has("chestplate") || has("tunic") {
        "i-chest"
    } else if has("leggings") || has("pants") {
        "i-legs"
    } else if has("boots") {
        "i-boots"
    } else if has("shield") {
        "i-shield"
    } else if has("potion") {
        "i-potion"
    } else if ["apple", "bread", "steak", "cooked", "beef", "pork", "carrot", "potato", "cookie", "melon", "stew", "fish", "chicken", "mutton", "pie"].iter().any(|f| has(f)) {
        "i-food"
    } else if m.is_empty() {
        "i-item"
    } else if ["wood", "plank", "log", "glass", "wool", "stone", "dirt", "clay", "terracotta", "concrete", "sand", "tnt", "ladder", "web", "brick", "obsidian", "block", "slab", "stairs", "fence", "ice", "snow", "leaves", "gravel", "ore", "quartz", "netherrack", "sponge"].iter().any(|b| has(b)) {
        "i-block"
    } else {
        "i-item"
    }
}

/// The colour an item is drawn in: its tier for tools and armour, its block colour otherwise.
pub fn tint(material: &str) -> [u8; 3] {
    let m = norm(material);
    let has = |s: &str| m.contains(s);
    if has("diamond") {
        [95, 212, 208]
    } else if has("netherite") {
        [138, 127, 133]
    } else if has("gold") {
        [242, 201, 76]
    } else if has("iron") {
        [216, 216, 216]
    } else if has("chain") {
        [160, 164, 168]
    } else if has("leather") {
        [176, 120, 76]
    } else if has("stone") && kind(material) != "i-block" {
        [154, 154, 154]
    } else if has("wood") && kind(material) != "i-block" || has("bow") || has("stick") {
        [181, 136, 84]
    } else if has("arrow") {
        [200, 200, 200]
    } else if has("apple") {
        [214, 72, 64]
    } else if kind(material) == "i-block" {
        pgm_world::colors::block_color(&m.replace(' ', "_"))
    } else {
        [200, 196, 188]
    }
}

/// An item's picture: its Minecraft texture when an install is found, else an outline icon.
pub(crate) fn glyph(material: &str, slot: f32, dye: Option<[u8; 3]>) -> AnyElement {
    // Whole multiples of 16 px keep the pixel art crisp.
    let size = ((slot * 0.73 / 16.).floor() * 16.).max(16.);
    match crate::textures::icon(material, dye) {
        Some(image) => gpui::img(image).size(px(size)).flex_none().into_any_element(),
        None => icon(kind(material), (slot * 0.5).round()).text_color(rgb3(tint(material), 1.)).into_any_element(),
    }
}

fn roman(n: i64) -> String {
    match n {
        1 => "I".into(),
        2 => "II".into(),
        3 => "III".into(),
        4 => "IV".into(),
        5 => "V".into(),
        n => n.to_string(),
    }
}

/// `sharpness:2;knockback` as (name, level) pairs.
fn enchantments(v: &str) -> Vec<(String, i64)> {
    v.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|e| match e.split_once(':') {
            Some((n, l)) => (n.trim().to_string(), l.trim().parse().unwrap_or(1)),
            None => (e.to_string(), 1),
        })
        .collect()
}

fn join_enchantments(list: &[(String, i64)]) -> String {
    list.iter().map(|(n, l)| if *l == 1 { n.clone() } else { format!("{n}:{l}") }).collect::<Vec<_>>().join(";")
}


/// Whether `material` can take its team's colour.
fn dyeable(material: &str) -> bool {
    let m = norm(material);
    ["leather", "wool", "glass", "clay", "terracotta", "concrete", "carpet", "banner"].iter().any(|d| m.contains(d))
}

/// A switch: the knob slides across with a slight stretch when flipped.
pub fn switch(key: &str, on: bool, flipped: Option<u64>) -> gpui::Stateful<gpui::Div> {
    const W: f32 = 30.;
    const H: f32 = 18.;
    const K: f32 = 12.;
    let (x_off, x_on) = (3., W - K - 3.);
    let fill = div().absolute().inset_0().rounded_full().bg(color(theme::ACCENT));
    let knob = div().absolute().top(px((H - K) / 2.)).h(px(K)).rounded_full();
    let (fill, knob): (AnyElement, AnyElement) = match flipped {
        Some(seq) => {
            let (a, b) = if on { (x_off, x_on) } else { (x_on, x_off) };
            let anim = || Animation::new(Duration::from_millis(220)).with_easing(motion::ease_in_out);
            (
                fill.with_animation(SharedString::from(format!("sw-fill-{key}-{seq}")), anim(), move |d, t| d.opacity(if on { t } else { 1. - t })).into_any_element(),
                knob.with_animation(SharedString::from(format!("sw-knob-{key}-{seq}")), anim(), move |d, t| {
                    let w = K * motion::knob_stretch(t);
                    let x = motion::lerp(a, b, t) - (w - K) * if on { 1. } else { 0. };
                    d.left(px(x)).w(px(w)).bg(if (t > 0.5) == on { color(theme::ON_ACCENT) } else { color(theme::INK_2) })
                })
                .into_any_element(),
            )
        }
        None => (fill.opacity(if on { 1. } else { 0. }).into_any_element(), knob.left(px(if on { x_on } else { x_off })).w(px(K)).bg(color(if on { theme::ON_ACCENT } else { theme::INK_2 })).into_any_element()),
    };
    div()
        .id(SharedString::from(format!("switch-{key}")))
        .flex_none()
        .relative()
        .w(px(W))
        .h(px(H))
        .rounded_full()
        .bg(color(theme::RAISED_2))
        .cursor_pointer()
        .child(fill)
        .child(knob)
}

impl Workspace {
    /// The kit, as an inventory with the selected slot's details beside it.
    pub fn render_kit(&mut self, kit: &Row, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (placed, rest) = items(kit);
        let team_cols: Vec<[u8; 3]> = self.editor().map(|e| pgm_xml::model::team_colors(e.read(cx).doc()).into_iter().map(|(_, c)| pgm_xml::model::chat_color(&c)).collect()).unwrap_or_default();
        let sel = self.kit_sel.as_ref().filter(|(k, _)| *k == kit.path).map(|(_, s)| s.clone());
        let kit_path = kit.path.clone();

        let mut grid = div().relative().flex_none().w(px(GRID_W)).h(px(GRID_H));
        let flight = self.kit_flight.as_ref().filter(|f| f.kit == kit.path);
        let keys = ARMOR.iter().map(|s| s.to_string()).chain((9..36).chain(0..9).map(|n| n.to_string()));
        for (i, key) in keys.enumerate() {
            let Some((x, y)) = slot_pos(&key) else { continue };
            let item = placed.iter().find(|p| p.key == key);
            let selected = sel.as_deref() == Some(key.as_str());
            let landing = flight.filter(|f| f.to == key).map(|f| f.seq);
            let mut slot = div()
                .id(SharedString::from(format!("slot-{}-{key}", kit.path)))
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(SLOT))
                .rounded(px(R))
                .bg(color(theme::RAISED))
                // Every slot is outlined, so the empty ones read as places to put things.
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .when(!selected, |d| d.hover(|s| s.bg(color(theme::RAISED_2)).border_color(color(theme::INK_3))))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .drag_over::<SlotDrag>(|s, _, _, _| s.bg(color(theme::ACCENT_FILL)));
            if ARMOR.contains(&key.as_str()) && item.is_none() {
                slot = slot.child(icon(match key.as_str() {
                    "helmet" => "i-helmet",
                    "chestplate" => "i-chest",
                    "leggings" => "i-legs",
                    _ => "i-boots",
                }, 20.).text_color(color(theme::HAIRLINE_STRONG)));
            }
            if let Some(it) = item {
                let mut content = div().size_full().relative().flex().items_center().justify_center().child(glyph(&it.material, SLOT, it.dye(&team_cols)));
                if it.amount > 1 {
                    content = content.child(div().absolute().right(px(4.)).bottom(px(1.)).font_family(theme::MONO).text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(color(theme::INK)).child(it.amount.to_string()));
                }
                if it.attr("enchantment").is_some_and(|e| !e.trim().is_empty()) {
                    content = content.child(div().absolute().top(px(5.)).right(px(5.)).size(px(5.)).rounded_full().bg(color(theme::ACCENT)));
                }
                if it.on("team-color") && !team_cols.is_empty() {
                    content = content.child(div().absolute().left(px(6.)).right(px(6.)).bottom(px(4.)).h(px(2.)).flex().children(team_cols.iter().map(|c| div().flex_1().h_full().bg(rgb3(*c, 1.)))));
                }
                if it.auto {
                    content = content.child(div().absolute().top(px(4.)).left(px(5.)).text_size(px(9.)).text_color(color(theme::INK_3)).child("auto"));
                }
                let content: AnyElement = match landing {
                    // Overlap: the item fades in as the flying copy lands.
                    Some(seq) => content
                        .with_animation(SharedString::from(format!("land-{seq}")), Animation::new(Duration::from_millis(motion::MOVE_MS + 60)), |d, t| d.opacity(((t - 0.6) / 0.4).clamp(0., 1.)))
                        .into_any_element(),
                    None => content.into_any_element(),
                };
                let tip = SharedString::from(if it.material.is_empty() { slot_name(&key) } else { format!("{} · {}", it.material, slot_name(&key)) });
                let drag = SlotDrag { kit: kit.path.clone(), key: key.clone(), path: it.path.clone(), material: it.material.clone(), dye: it.dye(&team_cols) };
                slot = slot.child(content).tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone())).into()).on_drag(drag, |d, _, _, cx| {
                    let (m, dye) = (d.material.clone(), d.dye);
                    cx.new(|_| DragTile(m, dye))
                });
            }
            {
                let (kp, k) = (kit_path.clone(), key.clone());
                slot = slot.on_click(cx.listener(move |this, _, _, cx| this.select_slot(&kp, &k, cx)));
            }
            {
                let (kp, k, target) = (kit_path.clone(), key.clone(), item.map(|t| (t.path.clone(), t.name.clone())));
                slot = slot.on_drop(cx.listener(move |this, d: &SlotDrag, _, cx| this.move_item(&kp, d, &k, target.clone(), cx)));
            }
            if self.pulse.as_deref() == Some(&format!("slot-{}-{key}", kit.path)) {
                slot = slot.child(div().absolute().left(px(SLOT / 2. - 4.)).top(px(SLOT / 2. - 4.)).size(px(8.)).child(motion::pulse_ring(SharedString::from(format!("pulse-{}-{key}-{}", kit.path, self.seq)), color(theme::ACCENT), 8.)));
            }
            grid = grid.child(motion::stagger_fade(slot, SharedString::from(format!("in-{}-{key}", kit.path)), i / 4));
        }
        // The selection ring: one element that moves from the old slot to the new one.
        if let Some((x, y)) = sel.as_deref().and_then(slot_pos) {
            let from = self.kit_ring_from.as_deref().and_then(slot_pos).unwrap_or((x, y));
            let ring = div().absolute().size(px(SLOT + 4.)).rounded(px(R + 2.)).border_2().border_color(color(theme::ACCENT));
            grid = grid.child(ring.with_animation(SharedString::from(format!("ring-{}-{}", kit.path, self.seq)), Animation::new(Duration::from_millis(200)).with_easing(motion::ease_in_out), move |d, t| {
                d.left(px(motion::lerp(from.0, x, t) - 2.)).top(px(motion::lerp(from.1, y, t) - 2.))
            }));
        }
        // An item that was just moved, travelling on an arc to its new slot.
        if let Some(f) = flight {
            if let (Some(a), Some(b)) = (slot_pos(&f.from), slot_pos(&f.to)) {
                let tile = div().absolute().size(px(SLOT)).rounded(px(R)).bg(color(theme::RAISED_2)).shadow_md().flex().items_center().justify_center().child(glyph(&f.material, SLOT, f.dye));
                grid = grid.child(tile.with_animation(SharedString::from(format!("flight-{}", f.seq)), Animation::new(Duration::from_millis(motion::MOVE_MS + 60)).with_easing(motion::ease_in_out), move |d, t| {
                    let (x, y) = motion::arc(a, b, 28., t);
                    d.left(px(x)).top(px(y)).opacity(if t >= 1. { 0. } else { 1. })
                }));
            }
        }

        let detail = match &sel {
            Some(key) => self.render_slot_detail(kit, &placed, key, ids, window, cx),
            None => theme::label("Select a slot to choose its item. Drag items to move them.").into_any_element(),
        };
        let mut col = div().flex().flex_col().gap(px(theme::S5));
        // The inventory keeps its full size: the selected slot's details sit beside
        // it, and only drop below on a window too narrow for both.
        let grid = div().flex_none().child(grid);
        col = col.child(div().flex().flex_wrap().items_start().gap(px(theme::S5)).child(grid).child(div().flex_1().min_w(px(240.)).child(detail)));
        // Effects and the rest, as a ledger whose last row adds them; items go in the inventory above.
        const NOT_ITEMS: &[&str] = &["effect", "clear", "health", "saturation", "foodlevel", "walk-speed", "fly"];
        let have: Vec<&str> = kit.children.iter().map(|c| c.name.as_str()).collect();
        let addable: &'static [&'static str] = kit.addable;
        let names: Vec<&'static str> = addable.iter().copied().filter(|n| NOT_ITEMS.contains(n) && (*n == "effect" || !have.contains(n))).collect();
        let rows: Vec<&super::modules::Row> = rest.iter().map(|&i| &kit.children[i]).collect();
        let open_one = rows.len() == 1;
        let ledger = self.render_ledger(kit, &rows, &names, 1, open_one, ids, window, cx);
        col = col.child(div().flex().flex_col().gap(px(theme::S3)).child(theme::h2("Effects & more")).child(ledger));
        col.into_any_element()
    }

    fn select_slot(&mut self, kit: &str, key: &str, cx: &mut Context<Self>) {
        let prev = self.kit_sel.as_ref().filter(|(k, _)| k == kit).map(|(_, s)| s.clone());
        if prev.as_deref() == Some(key) {
            return;
        }
        self.kit_ring_from = prev;
        self.kit_sel = Some((kit.to_string(), key.to_string()));
        self.kit_flight = None;
        self.seq += 1;
        cx.notify();
    }

    fn move_item(&mut self, kit: &str, d: &SlotDrag, to: &str, target: Option<(String, String)>, cx: &mut Context<Self>) {
        if d.kit != kit || d.key == to {
            return;
        }
        let to_armor = ARMOR.contains(&to);
        let from_armor = ARMOR.contains(&d.key.as_str());
        if to_armor || from_armor {
            self.message = Some((if to_armor { format!("Only a {to} goes in that slot.") } else { "Armour stays in its own slot.".into() }, true));
            cx.notify();
            return;
        }
        let (src, from, to_s) = (d.path.clone(), d.key.clone(), to.to_string());
        let other = target.filter(|(_, n)| n == "item").map(|(p, _)| p);
        self.edit_doc(cx, |doc| {
            let mut v = Vec::new();
            if let Some(el) = resolve(doc, &src) {
                v.extend(set_attr(doc, el, "slot", &to_s));
            }
            if let Some(el) = other.as_deref().and_then(|p| resolve(doc, p)) {
                v.extend(set_attr(doc, el, "slot", &from));
            }
            v
        });
        self.seq += 1;
        self.kit_flight = Some(Flight { kit: kit.to_string(), from: d.key.clone(), to: to.to_string(), material: d.material.clone(), dye: d.dye, seq: self.seq });
        self.kit_ring_from = self.kit_sel.as_ref().map(|(_, s)| s.clone());
        self.kit_sel = Some((kit.to_string(), to.to_string()));
        cx.notify();
    }

    fn put_item(&mut self, kit: &str, key: &str, material: &str, cx: &mut Context<Self>) {
        let material = material.trim().to_string();
        if material.is_empty() {
            return;
        }
        let xml = if ARMOR.contains(&key) { format!("<{key} material=\"{material}\"/>") } else { format!("<item slot=\"{key}\" material=\"{material}\"/>") };
        let k = kit.to_string();
        self.edit_doc(cx, |doc| resolve(doc, &k).and_then(|el| append_child(doc, el, &xml)).into_iter().collect());
        self.module_inputs.remove(&format!("{kit}/{key}@new"));
        self.confirm(format!("slot-{kit}-{key}"), cx);
    }

    /// Marks `key` as just done: it pulses once.
    pub fn confirm(&mut self, key: String, cx: &mut Context<Self>) {
        self.seq += 1;
        self.pulse = Some(key);
        cx.notify();
    }

    fn set_amount(&mut self, path: &str, v: i64, cx: &mut Context<Self>) {
        let p = path.to_string();
        self.edit_doc(cx, |doc| {
            let Some(el) = resolve(doc, &p) else { return Vec::new() };
            if v <= 1 { remove_attr(doc, el, "amount").into_iter().collect() } else { set_attr(doc, el, "amount", &v.to_string()).into_iter().collect() }
        });
        cx.notify();
    }

    fn flip(&mut self, path: &str, attr: &str, on: bool, cx: &mut Context<Self>) {
        self.seq += 1;
        self.flip = Some((format!("{path}@{attr}"), self.seq, std::time::Instant::now()));
        // Leave the attribute out when that already gives what was picked
        // (a parent's setting, else PGM's default); otherwise write it.
        let fallback = self.inherited_attr(path, attr, cx).map(|v| v.trim() == "true").unwrap_or_else(|| crate::panels::modules::bool_default(attr));
        let value = if on == fallback { "" } else if on { "true" } else { "false" };
        self.set_module_attr(path, attr, value, cx);
    }

    /// A switch for an element whose text is on/off (`<depletion>off</depletion>`):
    /// the same switch as a true/false attribute, writing `on` or `off` (or the pair it uses).
    pub fn text_switch(&self, path: &str, on: bool, values: (&'static str, &'static str), cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let key = format!("{path}@#text");
        let flipped = self.flip.as_ref().filter(|(k, _, when)| *k == key && when.elapsed() < FLIP_FRESH).map(|(_, at, _)| *at);
        let p = path.to_string();
        switch(&key, on, flipped).on_click(cx.listener(move |this, _, _, cx| {
            this.seq += 1;
            this.flip = Some((format!("{p}@#text"), this.seq, std::time::Instant::now()));
            this.set_module_text(&p, if on { values.1 } else { values.0 }, cx);
        }))
    }

    /// A switch for a true/false attribute, wired to the document.
    pub fn attr_switch(&self, path: &str, attr: &str, on: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let key = format!("{path}@{attr}");
        let flipped = self.flip.as_ref().filter(|(k, _, when)| *k == key && when.elapsed() < FLIP_FRESH).map(|(_, at, _)| *at);
        let (p, a) = (path.to_string(), attr.to_string());
        switch(&key, on, flipped).on_click(cx.listener(move |this, _, _, cx| this.flip(&p, &a, !on, cx)))
    }

    /// A material input with suggestions that open below it while it has focus.
    pub(crate) fn material_field(&mut self, key: String, value: &str, window: &mut Window, cx: &mut Context<Self>, on_pick: impl Fn(&mut Workspace, String, &mut Context<Workspace>) + Clone + 'static) -> AnyElement {
        let pick = on_pick.clone();
        let inp = self.module_input(key.clone(), value, false, "Type a material", window, cx, move |this, t, cx| pick(this, t, cx));
        let (typed, focused) = {
            let i = inp.read(cx);
            (i.content.trim().to_ascii_lowercase(), i.focus_handle.is_focused(window))
        };
        // The item's icon beside its name, so it reads as an item, not text.
        let shown = value.trim();
        let row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .size(px(theme::CONTROL_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(R))
                    .bg(color(theme::RAISED))
                    .child(if shown.is_empty() { icon("search", 13.).text_color(color(theme::INK_3)).into_any_element() } else { glyph(shown, 30., None) }),
            )
            .child(div().flex_1().min_w(px(0.)).child(inp));
        let mut col = div().relative().flex().flex_col().child(row);
        if focused {
            // Every block and item, 1.8 names first; newer ones are marked.
            // Until something new is typed, the whole list, the current one ticked.
            let query = if typed == shown.to_ascii_lowercase() { "" } else { typed.as_str() };
            let found = crate::catalog::search_materials(query, if query.is_empty() { 400 } else { 60 });
            if !found.is_empty() {
                let menu = div()
                    .id(SharedString::from(format!("{key}-sugs")))
                    .w(px(280.))
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .py(px(theme::S1))
                    .rounded(px(R))
                    .bg(color(theme::RAISED))
                    .border_1()
                    .border_color(color(theme::HAIRLINE_STRONG))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .children(found.into_iter().enumerate().map(|(i, mat)| {
                        let pick = on_pick.clone();
                        let m = mat.name.as_str();
                        let k = key.clone();
                        let current = mat.name.eq_ignore_ascii_case(shown) || mat.name.replace('_', " ").eq_ignore_ascii_case(&shown.replace('_', " "));
                        div()
                            .id(SharedString::from(format!("{key}-sug-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(theme::S2))
                            .px(px(theme::S2))
                            .h(px(28.))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .when(current, |d| d.bg(color(theme::ACCENT_FILL)))
                            .child(glyph(m, 32., None))
                            .child(div().flex_1().child(mat.label.clone().unwrap_or_else(|| m.to_string())))
                            .when(current, |d| d.child(icon("check", 13.).text_color(color(theme::ACCENT))))
                            .when(mat.label.is_some(), |d| d.child(div().pr(px(theme::S2)).font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK_3)).child(m)))
                            .when(mat.newer, |d| d.child(div().pr(px(theme::S2)).text_size(px(11.)).text_color(color(theme::INK_3)).child("1.9+")))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                // The field shows the pick, so losing focus doesn't save the half-typed text over it.
                                if let Some(i) = this.module_inputs.get(&k).cloned() {
                                    i.update(cx, |i, cx| i.set_content(m, cx));
                                }
                                pick(this, m.to_string(), cx);
                                w.blur(cx);
                            }))
                    }));
                col = col.child(motion::dropdown(menu, format!("{key}-menu"), true, theme::CONTROL_H + 4.));
            }
        }
        col.into_any_element()
    }

    /// A search box that suggests every enchantment not already on the item.
    fn enchantment_field(&mut self, path: &str, have: &[(String, i64)], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("{path}@ench-new");
        let add = |this: &mut Workspace, p: &str, l: &[(String, i64)], typed: &str, cx: &mut Context<Workspace>| {
            let mut l = l.to_vec();
            for (n, lv) in enchantments(typed) {
                let n = n.trim().to_ascii_lowercase().replace(' ', "_");
                if !n.is_empty() && !l.iter().any(|(h, _)| *h == n) {
                    l.push((n, lv));
                }
            }
            this.set_module_attr(p, "enchantment", &join_enchantments(&l), cx);
            if let Some(i) = this.module_inputs.get(&format!("{p}@ench-new")) {
                i.update(cx, |i, cx| i.set_content("", cx));
            }
        };
        let (p, l) = (path.to_string(), have.to_vec());
        let inp = self.module_input(key.clone(), "", false, "Add an enchantment", window, cx, move |this, t, cx| add(this, &p, &l, &t, cx));
        // Adding waits for Enter or a pick: a half-typed name shouldn't be added on blur.
        inp.update(cx, |i, _| i.commit_on_blur = false);
        let (typed, focused) = {
            let i = inp.read(cx);
            (i.content.trim().to_ascii_lowercase().replace(' ', "_"), i.focus_handle.is_focused(window))
        };
        // The same shape as every item search: an icon box, then the field.
        let row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().size(px(theme::CONTROL_H)).flex_none().flex().items_center().justify_center().rounded(px(R)).bg(color(theme::RAISED)).child(icon("search", 13.).text_color(color(theme::INK_3))))
            .child(div().flex_1().min_w(px(0.)).child(inp));
        let mut col = div().relative().flex().flex_col().child(row);
        if focused {
            let found: Vec<(&'static str, i64)> = crate::catalog::ENCHANTMENTS.iter().copied().filter(|(n, _)| !have.iter().any(|(h, _)| h == n) && (typed.is_empty() || n.contains(typed.as_str()))).collect();
            if !found.is_empty() {
                let menu = div()
                    .id(SharedString::from(format!("{key}-sugs")))
                    .w(px(260.))
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .py(px(theme::S1))
                    .rounded(px(R))
                    .bg(color(theme::RAISED))
                    .border_1()
                    .border_color(color(theme::HAIRLINE_STRONG))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .children(found.into_iter().enumerate().map(|(i, (n, max))| {
                        let (p, l) = (path.to_string(), have.to_vec());
                        div()
                            .id(SharedString::from(format!("{key}-sug-{i}")))
                            .flex()
                            .items_center()
                            .px(px(theme::S3))
                            .h(px(28.))
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RAISED_2)))
                            .child(div().flex_1().child(n.replace('_', " ")))
                            .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(color(theme::INK_3)).child(if max > 1 { format!("to {}", roman(max)) } else { String::new() }))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                add(this, &p, &l, n, cx);
                            }))
                    }));
                col = col.child(motion::dropdown(menu, format!("{key}-menu"), true, theme::CONTROL_H + 4.));
            }
        }
        col.into_any_element()
    }

    fn render_slot_detail(&mut self, kit: &Row, placed: &[Item], key: &str, ids: &HashMap<Namespace, Vec<String>>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let kit_path = kit.path.clone();
        let Some(it) = placed.iter().find(|p| p.key == key) else {
            let (kp, k) = (kit_path.clone(), key.to_string());
            let field = self.material_field(format!("{kit_path}/{key}@new"), "", window, cx, move |this, m, cx| this.put_item(&kp, &k, &m, cx));
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::S3))
                .child(div().flex().flex_col().gap(px(2.)).child(theme::h2("Empty")).child(theme::label(slot_name(key))))
                .child(theme::field_row("Material", field))
                .into_any_element();
        };
        let path = it.path.clone();
        let title = if it.material.is_empty() {
            "No material".to_string()
        } else {
            let m = it.material.replace('_', " ");
            let mut c = m.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(theme::S3))
            .child(div().size(px(SLOT)).flex_none().rounded(px(R)).bg(color(theme::RAISED)).flex().items_center().justify_center().child(glyph(&it.material, SLOT, it.dye(&[]))))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(theme::h2(title))
                    .child(theme::label(if it.auto { format!("{} · first free slot", slot_name(key)) } else { slot_name(key) })),
            )
            .child({
                let p = path.clone();
                theme::danger_icon_button(SharedString::from(format!("del-item-{path}")), "trash")
                    .tooltip(|_, cx| cx.new(|_| Tooltip("Remove item (⌘Z undoes)".into())).into())
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_module_element(&p, cx)))
            });

        let mut rows = div().flex().flex_col().gap(px(theme::S1));
        let p = path.clone();
        let mfield = self.material_field(format!("{path}@material"), &it.material, window, cx, move |this, m, cx| this.set_module_attr(&p, "material", &m, cx));
        rows = rows.child(theme::field_row("Material", mfield));

        if it.name == "item" {
            // Type the number, or step it with − and +.
            let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
            let start = it.amount;
            // A whole number from 1 to a full stack; anything else shakes.
            let amount_input = self.module_input(format!("{path}@amount"), &start.to_string(), true, "1", window, cx, move |this, t, cx| {
                if let Ok(n) = t.trim().parse::<i64>() {
                    this.set_amount(&p3, n, cx);
                }
            });
            crate::panels::modules::checked(&amount_input, Some(std::rc::Rc::new(|s: &str| crate::validate::whole_in(s, 1, MAX_STACK))), cx);
            let stepper = div()
                .flex()
                .items_center()
                .gap(px(theme::S1))
                .child(theme::icon_button(SharedString::from(format!("dec-{path}")), "minus").on_click(cx.listener(move |this, _, _, cx| this.set_amount(&p1, (start - 1).max(1), cx))))
                .child(div().w(px(theme::NUM_W)).child(amount_input))
                .child(theme::icon_button(SharedString::from(format!("inc-{path}")), "plus").on_click(cx.listener(move |this, _, _, cx| this.set_amount(&p2, (start + 1).min(MAX_STACK), cx))));
            rows = rows.child(theme::field_row("Amount", stepper));
        }
        rows = rows.child(theme::field_row("Unbreakable", self.attr_switch(&path, "unbreakable", it.on("unbreakable"), cx)));
        if dyeable(&it.material) || it.attr("team-color").is_some() {
            rows = rows.child(theme::field_row("Team colour", self.attr_switch(&path, "team-color", it.on("team-color"), cx)));
        }

        // Enchantments as a list: name, level (− and +), remove; adding one searches every enchantment.
        let list = enchantments(it.attr("enchantment").unwrap_or(""));
        let mut ench = div().flex().flex_col().gap(px(2.));
        for (i, (name, level)) in list.iter().enumerate() {
            let max = crate::catalog::ENCHANTMENTS.iter().find(|(n, _)| *n == name.as_str()).map(|(_, m)| *m).unwrap_or(10);
            let set_level = |l: &Vec<(String, i64)>, to: i64| {
                let mut l = l.clone();
                l[i].1 = to;
                l
            };
            let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
            let (down, up, rm) = (set_level(&list, (level - 1).max(1)), set_level(&list, level + 1), {
                let mut l = list.clone();
                l.remove(i);
                l
            });
            let (lvl, lv) = (*level, *level);
            ench = ench.child(
                div()
                    .id(SharedString::from(format!("ench-{path}-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(theme::S1))
                    .h(px(30.))
                    .child(div().flex_1().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.replace('_', " ")))
                    .child(theme::icon_button(SharedString::from(format!("ench-dn-{path}-{i}")), "minus").when(lvl <= 1, |d| d.opacity(0.4)).on_click(cx.listener(move |this, _, _, cx| {
                        if lvl > 1 {
                            this.set_module_attr(&p1, "enchantment", &join_enchantments(&down), cx);
                        }
                    })))
                    .child(div().w(px(32.)).text_center().font_family(theme::MONO).text_color(color(if lv > max { theme::WARN } else { theme::INK })).child(roman(lv)))
                    .child(theme::icon_button(SharedString::from(format!("ench-up-{path}-{i}")), "plus").on_click(cx.listener(move |this, _, _, cx| this.set_module_attr(&p2, "enchantment", &join_enchantments(&up), cx))))
                    .child(theme::danger_icon_button(SharedString::from(format!("rm-ench-{path}-{i}")), "close").tooltip(|_, cx| cx.new(|_| Tooltip("Remove enchantment".into())).into()).on_click(cx.listener(move |this, _, _, cx| {
                        this.set_module_attr(&p3, "enchantment", &join_enchantments(&rm), cx);
                    })))
                    .when(lv > max, |d| d.tooltip(move |_, cx| cx.new(|_| Tooltip(format!("Above the usual top level, {}", roman(max)).into())).into())),
            );
        }
        let add = self.enchantment_field(&path, &list, window, cx);
        rows = rows.child(theme::field_row("Enchantments", div().flex().flex_col().gap(px(theme::S1)).child(ench).child(add)));

        // Anything else set on it, as ordinary fields.
        let handled = ["slot", "material", "amount", "unbreakable", "team-color", "enchantment"];
        let parent = Some("kit");
        let mut extra = div().flex().flex_col().gap(px(theme::S1));
        for (name, value) in it.attrs.iter().filter(|(n, _)| !handled.contains(&n.as_str())) {
            let spec = schema::field(parent, &it.name, name);
            extra = extra.child(self.render_field(&path, name, Some(value), spec, ids, window, cx));
        }
        let spec = schema::element(parent, &it.name);
        let unset: Vec<&'static schema::Field> = spec.map(|s| s.fields.iter().filter(|f| !handled.contains(&f.name) && it.attr(f.name).is_none()).collect()).unwrap_or_default();
        let pending: Vec<&'static schema::Field> = unset.iter().copied().filter(|f| self.module_pending.contains(&format!("{path}@{}", f.name))).collect();
        for f in pending {
            extra = extra.child(self.render_field(&path, f.name, None, Some(f), ids, window, cx));
        }
        let more = self.add_property_menu(&path, &unset, cx);

        div()
            .flex()
            .flex_col()
            .gap(px(theme::S4))
            .child(header)
            .child(rows)
            .child(extra)
            .child(more)
            .into_any_element()
    }

    /// The settings that aren't set yet, as dashed pills: the first few by name,
    /// the rest under "More…".
    pub fn add_property_menu(&mut self, path: &str, unset: &[&'static schema::Field], cx: &mut Context<Self>) -> AnyElement {
        const SHOWN: usize = 4;
        let unset: Vec<&'static schema::Field> = unset.iter().copied().filter(|f| !self.module_pending.contains(&format!("{path}@{}", f.name))).collect();
        if unset.is_empty() {
            return div().into_any_element();
        }
        // All of them when one more pill would do; else the first three and More.
        let split = if unset.len() <= SHOWN { unset.len() } else { SHOWN - 1 };
        let (front, rest) = unset.split_at(split);
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
        for f in front {
            let mut pill = theme::add_pill(SharedString::from(format!("pill-{path}@{}", f.name)), format!("+ {}", theme::sentence(f.name)));
            if !f.about.is_empty() {
                let tip = SharedString::from(f.about);
                pill = pill.tooltip(move |_, cx| cx.new(|_| crate::viewport::Tooltip(tip.clone())).into());
            }
            let k = format!("{path}@{}", f.name);
            row = row.child(pill.on_click(cx.listener(move |this, _, _, cx| this.add_pending(&k, cx))));
        }
        if rest.is_empty() {
            return row.into_any_element();
        }
        let key = format!("{path}+prop");
        let open = self.module_popup.as_deref() == Some(key.as_str());
        let exiting = !open && self.popup_exit.as_deref() == Some(key.as_str());
        let k = key.clone();
        let trigger = theme::add_pill(SharedString::from(format!("prop-{path}")), "More…").border_color(theme::alpha(theme::BG, 0.)).on_click(cx.listener(move |this, _, _, cx| this.toggle_popup(&k, cx)));
        let mut wrap = div().relative().flex().child(trigger);
        if open || exiting {
            let mut menu = div()
                .w(px(300.))
                .py(px(theme::S1))
                .rounded(px(R))
                .bg(color(theme::RAISED))
                .border_1()
                .border_color(color(theme::HAIRLINE_STRONG))
                .shadow_lg()
                .flex()
                .flex_col();
            for &f in rest {
                let item = div()
                    .id(SharedString::from(format!("prop-{path}@{}", f.name)))
                    .flex()
                    .flex_col()
                    .px(px(theme::S3))
                    .py(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(theme::RAISED_2)))
                    .child(div().child(theme::sentence(f.name)))
                    .when(!f.about.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(color(theme::INK_3)).child(f.about)))
                    .on_click({
                        let k = format!("{path}@{}", f.name);
                        cx.listener(move |this, _, _, cx| this.add_pending(&k, cx))
                    });
                menu = menu.child(item);
            }
            let menu = menu.when(open, |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx))));
            wrap = wrap.child(motion::dropdown(menu, format!("{key}-{}", self.seq), open, 30.));
        }
        row.child(wrap).into_any_element()
    }

    /// Shows an unset field's control, ready to fill in.
    fn add_pending(&mut self, key: &str, cx: &mut Context<Self>) {
        self.module_pending.insert(key.to_string());
        self.module_popup = None;
        cx.notify();
    }

    /// Opens or closes a popup; a closing one stays for its exit transition.
    pub fn toggle_popup(&mut self, key: &str, cx: &mut Context<Self>) {
        // The mouse-down that reached this trigger already closed its menu.
        if self.popup_closed.as_ref().is_some_and(|(k, at)| k == key && at.elapsed() < Duration::from_millis(300)) {
            self.popup_closed = None;
            return;
        }
        if self.module_popup.as_deref() == Some(key) {
            self.close_popup(cx);
        } else {
            self.module_popup = Some(key.to_string());
            self.popup_exit = None;
            // Each menu opens at its top.
            self.menu_scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub fn close_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(k) = self.module_popup.take() {
            self.popup_closed = Some((k.clone(), std::time::Instant::now()));
            self.seq += 1;
            self.popup_exit = Some(k.clone());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(motion::EXIT_MS)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.popup_exit.as_deref() == Some(k.as_str()) {
                        this.popup_exit = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_parse_and_place() {
        assert_eq!(slot_key("4").as_deref(), Some("4"));
        assert_eq!(slot_key("hotbar.2").as_deref(), Some("2"));
        assert_eq!(slot_key("inventory.0").as_deref(), Some("9"));
        assert_eq!(slot_key("slot.armor.head").as_deref(), Some("helmet"));
        assert_eq!(slot_key("40"), None);
        assert_eq!(slot_pos("0"), Some((STEP + SPLIT, 3. * STEP + SPLIT)));
        assert_eq!(slot_pos("9"), Some((STEP + SPLIT, 0.)));
        assert_eq!(slot_pos("boots"), Some((0., 3. * STEP + SPLIT)));
        assert_eq!(slot_name("10"), "Inventory row 1, column 2");
    }

    #[test]
    fn items_and_enchantments() {
        assert_eq!(kind("iron sword"), "i-sword");
        assert_eq!(kind("bowl"), "i-item");
        assert_eq!(kind("diamond_pickaxe"), "i-pick");
        assert_eq!(kind("stained glass"), "i-block");
        assert_eq!(kind("golden apple"), "i-food");
        let e = enchantments("sharpness:2; knockback");
        assert_eq!(e, vec![("sharpness".into(), 2), ("knockback".into(), 1)]);
        assert_eq!(join_enchantments(&e), "sharpness:2;knockback");
    }
}

/// How long after a flip a switch still animates: drawn again later (a
/// section reopened), it just shows its state.
pub const FLIP_FRESH: std::time::Duration = std::time::Duration::from_millis(400);

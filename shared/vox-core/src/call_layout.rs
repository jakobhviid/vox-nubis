//! How a call's tiles are laid out (DESIGN.md, "The call window"), as pure functions every app shares: what is on the
//! stage, the order of the grid and the strip, the grid's pages, what is hidden, where the strip goes, and which video
//! layer each tile asks the media server for.
//!
//! - **The chosen layout holds:** the grid or the speaker view, as the person chose it ([`LayoutChoice`]), whatever
//!   the number of people. Separate from it, a shared screen takes the stage while it is shared, with the people in a
//!   strip, and the chosen layout comes back when the share ends.
//! - **A tile clicked** goes on the stage, a person instead of a shared screen too, until it is clicked again
//!   ([`LayoutState::click`]). **A pin** is for oneself: the pinned person stays on the speaker view's stage and
//!   first in the grid ([`LayoutState::toggle_pin`]).
//! - **The grid** holds at most [`PAGE_SIZE`] tiles a page. Its order stays as it was shown, and changes only to bring
//!   someone more relevant onto the first page: one who is speaking, then one who spoke in the last
//!   [`RECENT_SPEAKER_MS`], then a camera that is on, over one who is none of these ([`LayoutState::arrange`]). A
//!   later page's tiles keep the first page's size, as Teams keeps them ([`Arrangement::grid_cells`]).
//! - **Several shares:** one on the stage (the newest, or the one gone to), the others first in the strip, to click
//!   or to go through ([`LayoutState::next_share`]).
//! - **Hidden:** participants without video, and one's own tile, each where the person asked; a share shown in a
//!   window of its own leaves the stage.
//! - **Compact** (Linux's Compact View, entered by hand or while this client shares; the Mac's mini window): one tile
//!   alone, [`LayoutState::mini_stage`]'s: a share, else the pinned person, else the active speaker
//!   (`mini_call::ActiveSpeaker`, who holds the stage a while), else the first of the others; nobody else, one's own
//!   included.
//!
//! The apps feed [`LayoutState::arrange`] the tiles as they are and draw the [`Arrangement`] it gives.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::mini_call::ActiveSpeaker;

/// At most this many tiles on a page of the grid: four by four, past which a face is too small to read.
pub const PAGE_SIZE: usize = 16;

/// One who started speaking this recently (milliseconds) counts as a recent speaker, for the grid's first page.
pub const RECENT_SPEAKER_MS: u64 = 30_000;

/// A strip tile's size, in points, and the space beside it: the strip's width at the side, its height below.
pub const STRIP_TILE_WIDTH: f64 = 160.0;
pub const STRIP_TILE_HEIGHT: f64 = 90.0;
pub const STRIP_SPACING: f64 = 8.0;

/// The layout the person chose for the call; it holds, whatever the number of people.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutChoice {
    /// Everyone in a grid, page by page.
    #[default]
    Grid,
    /// One on the stage (the pinned person, else who started speaking last), the others in a strip.
    Speaker,
}

impl LayoutChoice {
    /// The other one, for a key that switches between them.
    pub fn other(self) -> Self {
        match self {
            Self::Grid => Self::Speaker,
            Self::Speaker => Self::Grid,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Speaker => "speaker",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::Grid, Self::Speaker].into_iter().find(|choice| choice.key() == key)
    }
}

/// Where the strip of people goes while something is on the stage: the setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripPlacement {
    /// Whichever leaves the stage the larger: at the side on a wide window, below on a narrow one.
    #[default]
    Auto,
    Side,
    Below,
}

impl StripPlacement {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Side => "side",
            Self::Below => "below",
        }
    }

    /// The setting's value; anything else is [`StripPlacement::Auto`].
    pub fn parse(key: &str) -> Self {
        [Self::Side, Self::Below].into_iter().find(|placement| placement.key() == key).unwrap_or_default()
    }
}

/// Where the strip is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripSide {
    /// A column at the stage's right.
    Side,
    /// A row under the stage.
    Below,
}

/// Where the strip goes for the stage's size in points (the area the stage and the strip share): as the setting says,
/// or with [`StripPlacement::Auto`] wherever a 16:9 picture on the stage comes out the larger.
pub fn strip_side(placement: StripPlacement, width: f64, height: f64) -> StripSide {
    match placement {
        StripPlacement::Side => StripSide::Side,
        StripPlacement::Below => StripSide::Below,
        StripPlacement::Auto => {
            let picture = |width: f64, height: f64| {
                let (width, height) = (width.max(0.0), height.max(0.0));
                let fitted = width.min(height * 16.0 / 9.0);
                fitted * fitted * 9.0 / 16.0
            };
            let side = picture(width - STRIP_TILE_WIDTH - STRIP_SPACING, height);
            let below = picture(width, height - STRIP_TILE_HEIGHT - STRIP_SPACING);
            if side > below { StripSide::Side } else { StripSide::Below }
        }
    }
}

/// What a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    /// One's own camera.
    Own,
    /// Another participant.
    Person,
    /// A shared screen.
    Screen,
}

/// A tile as the app knows it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub key: String,
    pub kind: TileKind,
    /// Their camera is on, as they tell it (a screen always is).
    pub camera_on: bool,
    /// Speaking now.
    pub speaking: bool,
    /// When they last started speaking, in the app's milliseconds (any clock that only goes forward).
    pub last_spoke_ms: Option<u64>,
}

impl Tile {
    pub fn new(key: &str, kind: TileKind) -> Self {
        Tile { key: key.to_string(), kind, camera_on: true, speaking: false, last_spoke_ms: None }
    }
}

/// How the stage is laid out now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrangement {
    /// Nobody else is in the call: the conversation's picture, and one's own tile in a corner (`own`, unless hidden).
    Waiting { own: Option<String> },
    /// One other, filling the stage, and one's own tile in a corner (unless hidden).
    Solo { other: String, own: Option<String> },
    /// A page of the grid: its tiles in order, `across` to a line; `page` of `pages`, from 0. `across` is the first
    /// page's, so a last page that is not full keeps its tiles' size; `cells` is what the page is laid out for
    /// ([`Arrangement::grid_cells`]).
    Grid { tiles: Vec<String>, across: u32, page: usize, pages: usize, cells: usize },
    /// One tile on the stage, the rest in the strip at its side or below it.
    Stage { stage: String, strip: Vec<String>, side: StripSide },
}

impl Arrangement {
    /// Whether the tile is shown.
    pub fn shows(&self, key: &str) -> bool {
        match self {
            Self::Waiting { own } => own.as_deref() == Some(key),
            Self::Solo { other, own } => other == key || own.as_deref() == Some(key),
            Self::Grid { tiles, .. } => tiles.iter().any(|tile| tile == key),
            Self::Stage { stage, strip, .. } => stage == key || strip.iter().any(|tile| tile == key),
        }
    }

    /// The cells a page of the grid is laid out for: its tiles, or a full page's where there are several pages, so the
    /// last one's tiles are as large as the first one's and the rest of it stays empty. 0 outside the grid.
    pub fn grid_cells(&self) -> usize {
        match self {
            Self::Grid { cells, .. } => *cells,
            _ => 0,
        }
    }
}

/// The video a tile asks the media server for, where it has simulcast (the HPB's Janus): the layer that fits the
/// tile's size, or none while the tile is not shown, which saves the decoding (and the battery).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    High,
    Medium,
    Low,
    Paused,
}

impl Layer {
    /// The simulcast layer and its temporal layer (0 the lowest of each: fewer pictures a second), or `None` for
    /// paused. The strip's small tiles take the lowest size at a lower rate.
    pub fn simulcast(self) -> Option<(u8, u8)> {
        match self {
            Self::High => Some((2, 2)),
            Self::Medium => Some((1, 2)),
            Self::Low => Some((0, 1)),
            Self::Paused => None,
        }
    }
}

/// What is kept of a conversation's layout between calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Remembered {
    pub layout: LayoutChoice,
    pub hide_without_video: bool,
}

/// What the person chose for the layout of one call, and what the layout keeps between arrangements.
#[derive(Clone, Debug, Default)]
pub struct LayoutState {
    pub choice: LayoutChoice,
    pub strip: StripPlacement,
    /// Participants whose camera is off are not shown (unless pinned or clicked onto the stage).
    pub hide_without_video: bool,
    /// One's own tile is not shown, to oneself.
    pub hide_own: bool,
    /// The compact view (Linux's Compact View, also while this client shares): one tile, nobody in a strip or a corner.
    pub compact: bool,
    /// Who speaks on a stage of one ([`LayoutState::mini_stage`]).
    active: ActiveSpeaker,
    /// The tile clicked onto the stage, over anything else, until it is clicked again.
    focused: Option<String>,
    pinned: Option<String>,
    /// The share gone to while several are shared; else the newest is on the stage.
    chosen_share: Option<String>,
    /// Shares shown in a window of their own.
    popped_out: Vec<String>,
    page: usize,
    /// Tiles to a page of the grid where it is not [`PAGE_SIZE`] (0): a Dev build's, for a check with fewer people.
    pub page_size: usize,
    /// The others' tiles in the order last shown, so a tile moves only when the first page must take someone in.
    order: Vec<String>,
}

impl LayoutState {
    pub fn new(remembered: Remembered, strip: StripPlacement) -> Self {
        LayoutState { choice: remembered.layout, hide_without_video: remembered.hide_without_video, strip, ..Default::default() }
    }

    pub fn remembered(&self) -> Remembered {
        Remembered { layout: self.choice, hide_without_video: self.hide_without_video }
    }

    pub fn focused(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    pub fn pinned(&self) -> Option<&str> {
        self.pinned.as_deref()
    }

    pub fn is_popped_out(&self, key: &str) -> bool {
        self.popped_out.iter().any(|popped| popped == key)
    }

    /// A tile clicked: onto the stage, or, when it is there by a click already, back to the layout.
    pub fn click(&mut self, key: &str) {
        if self.focused.as_deref() == Some(key) {
            self.focused = None;
        } else {
            self.focused = Some(key.to_string());
        }
    }

    /// Back to the layout from a tile clicked onto the stage; whether there was one.
    pub fn back(&mut self) -> bool {
        self.focused.take().is_some()
    }

    /// Pins a tile for oneself, or unpins it when it is pinned.
    pub fn toggle_pin(&mut self, key: &str) {
        if self.pinned.as_deref() == Some(key) {
            self.pinned = None;
        } else {
            self.pinned = Some(key.to_string());
        }
    }

    /// Pins who is speaking (or spoke last), or unpins whoever is pinned; whether anything changed.
    pub fn pin_speaker(&mut self, tiles: &[Tile]) -> bool {
        if self.pinned.take().is_some() {
            return true;
        }
        self.pinned = speaker(tiles.iter().filter(|tile| tile.kind == TileKind::Person)).map(|tile| tile.key.clone());
        self.pinned.is_some()
    }

    /// Goes to the next shared screen on the stage (from a person clicked onto it, to the share that was there);
    /// whether there is one.
    pub fn next_share(&mut self, tiles: &[Tile]) -> bool {
        let shares: Vec<&str> = tiles.iter().filter(|tile| tile.kind == TileKind::Screen && !self.is_popped_out(&tile.key)).map(|tile| tile.key.as_str()).collect();
        let Some(current) = self.current_share(&shares) else { return false };
        let on_a_share = self.focused.as_deref().is_none_or(|focused| shares.contains(&focused));
        let next = match on_a_share {
            true => {
                let index = shares.iter().position(|share| *share == current).unwrap_or(0);
                shares[(index + 1) % shares.len()]
            }
            false => current,
        };
        self.focused = None;
        self.chosen_share = Some(next.to_string());
        true
    }

    /// The share on the stage of those shown: the one clicked, else the one gone to, else the newest.
    fn current_share<'a>(&self, shares: &[&'a str]) -> Option<&'a str> {
        let pick = |wanted: Option<&str>| wanted.and_then(|wanted| shares.iter().find(|share| **share == wanted).copied());
        pick(self.focused.as_deref()).or_else(|| pick(self.chosen_share.as_deref())).or_else(|| shares.last().copied())
    }

    /// A share shown in a window of its own (`out`), or back in the call's.
    pub fn pop_out(&mut self, key: &str, out: bool) {
        self.popped_out.retain(|popped| popped != key);
        if out {
            self.popped_out.push(key.to_string());
            if self.focused.as_deref() == Some(key) {
                self.focused = None;
            }
        }
    }

    /// What a tile's menu offers now, in its order (DESIGN.md, "The call window"): Put on Stage, or Back to Layout
    /// while it is there by a click (neither on the tile the layout itself puts on the stage), then Hide My Video on
    /// one's own tile, Open in New Window on a shared screen, and Pin for Me or Unpin on another person's.
    pub fn tile_menu(&self, arrangement: &Arrangement, key: &str, kind: TileKind) -> Vec<TileAction> {
        let mut menu = Vec::new();
        let staged = self.focused() == Some(key);
        let on_stage = matches!(arrangement, Arrangement::Stage { stage, .. } if stage == key);
        if staged {
            menu.push(TileAction::BackToLayout);
        } else if !on_stage {
            menu.push(TileAction::PutOnStage);
        }
        menu.push(match kind {
            TileKind::Own => TileAction::HideMyVideo,
            TileKind::Screen => TileAction::OpenInNewWindow,
            TileKind::Person if self.pinned() == Some(key) => TileAction::Unpin,
            TileKind::Person => TileAction::PinForMe,
        });
        menu
    }

    /// Tiles to a page of the grid: [`PAGE_SIZE`], unless [`LayoutState::page_size`] says fewer.
    pub fn page_size(&self) -> usize {
        if self.page_size == 0 { PAGE_SIZE } else { self.page_size.min(PAGE_SIZE) }
    }

    /// The grid's next (`forward`) or previous page; whether there is one. The page is checked against the grid's
    /// pages at the next arrangement.
    pub fn turn_page(&mut self, forward: bool, pages: usize) -> bool {
        match forward {
            true if self.page + 1 < pages => self.page += 1,
            false if self.page > 0 => self.page -= 1,
            _ => return false,
        }
        true
    }

    /// The layout for the tiles as they are (`tiles`: one's own, the others and the shares, in the order they came),
    /// at `now_ms` (the same clock as [`Tile::last_spoke_ms`]), on a stage of `width` by `height` points, `narrow`
    /// when the grid takes one tile to a line. What went away is forgotten: a pin, a click, the share gone to.
    pub fn arrange(&mut self, tiles: &[Tile], now_ms: u64, width: f64, height: f64, narrow: bool) -> Arrangement {
        let present = |key: &Option<String>| key.as_ref().is_some_and(|key| tiles.iter().any(|tile| tile.key == *key));
        for kept in [&mut self.focused, &mut self.pinned, &mut self.chosen_share] {
            if !present(kept) {
                *kept = None;
            }
        }
        self.popped_out.retain(|popped| tiles.iter().any(|tile| tile.key == *popped));
        // The others' order: as last shown, newcomers after.
        self.order.retain(|key| tiles.iter().any(|tile| tile.key == *key && tile.kind == TileKind::Person));
        for tile in tiles.iter().filter(|tile| tile.kind == TileKind::Person) {
            if !self.order.contains(&tile.key) {
                self.order.push(tile.key.clone());
            }
        }

        let own = tiles.iter().find(|tile| tile.kind == TileKind::Own && !self.hide_own).map(|tile| tile.key.clone());
        if !tiles.iter().any(|tile| tile.kind != TileKind::Own) {
            return Arrangement::Waiting { own };
        }
        let shown = |tile: &Tile| match tile.kind {
            TileKind::Own => !self.hide_own,
            TileKind::Screen => !self.is_popped_out(&tile.key),
            TileKind::Person => {
                tile.camera_on || !self.hide_without_video || self.pinned.as_deref() == Some(&tile.key) || self.focused.as_deref() == Some(&tile.key)
            }
        };
        let visible: Vec<&Tile> = tiles.iter().filter(|tile| shown(tile)).collect();
        if !visible.iter().any(|tile| self.focused.as_deref() == Some(&tile.key)) {
            self.focused = None;
        }
        let pinned = self.pinned.clone().filter(|pinned| visible.iter().any(|tile| tile.key == *pinned));
        let shares: Vec<&str> = visible.iter().filter(|tile| tile.kind == TileKind::Screen).map(|tile| tile.key.as_str()).collect();
        let people: Vec<&Tile> = visible.iter().copied().filter(|tile| tile.kind == TileKind::Person).collect();

        // The first page takes in whoever is more relevant than someone on it.
        let page_size = self.page_size();
        let slots = page_size.saturating_sub(own.iter().count() + pinned.iter().count());
        self.promote(&people, pinned.as_deref(), slots, now_ms);
        let ordered: Vec<String> = self.order.iter().filter(|key| people.iter().any(|tile| tile.key == **key) && pinned.as_deref() != Some(key.as_str())).cloned().collect();

        if self.compact {
            if let Some(other) = self.choose_one(&shares, pinned.as_deref(), &people, &ordered, now_ms) {
                return Arrangement::Solo { other, own: None };
            }
        }
        let stage = self.focused.clone().or_else(|| self.current_share(&shares).map(str::to_string)).or_else(|| match self.choice {
            LayoutChoice::Speaker if people.len() >= 2 => pinned.clone().or_else(|| speaker(people.iter().copied()).map(|tile| tile.key.clone())).or_else(|| ordered.first().cloned()),
            _ => None,
        });
        if let Some(stage) = stage {
            // The strip: one's own, the other shares, the pinned person, then the others in order.
            let strip = own
                .iter()
                .cloned()
                .chain(shares.iter().map(|share| share.to_string()))
                .chain(pinned.iter().cloned())
                .chain(ordered)
                .filter(|key| *key != stage)
                .collect();
            return Arrangement::Stage { stage, strip, side: strip_side(self.strip, width, height) };
        }
        if people.len() == 1 {
            return Arrangement::Solo { other: people[0].key.clone(), own };
        }
        let all: Vec<String> = pinned.into_iter().chain(own).chain(ordered).collect();
        let pages = all.len().div_ceil(page_size).max(1);
        self.page = self.page.min(pages - 1);
        let tiles: Vec<String> = all.into_iter().skip(self.page * page_size).take(page_size).collect();
        let cells = if pages > 1 { page_size } else { tiles.len() };
        let across = match cells {
            _ if narrow => 1,
            0 | 1 => 1,
            2..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        Arrangement::Grid { tiles, across, page: self.page, pages, cells }
    }

    /// The one tile of a stage of one (the Mac's mini window, Linux's Compact View): a shared screen, else the pinned
    /// person, else the active speaker, else the first of the others; `None` while nobody else is in the call (the
    /// conversation's picture then). Hidden participants count, as one tile has room for nothing but who matters.
    pub fn mini_stage(&mut self, tiles: &[Tile], now_ms: u64) -> Option<String> {
        let shares: Vec<&str> = tiles.iter().filter(|tile| tile.kind == TileKind::Screen && !self.is_popped_out(&tile.key)).map(|tile| tile.key.as_str()).collect();
        let people: Vec<&Tile> = tiles.iter().filter(|tile| tile.kind == TileKind::Person).collect();
        let pinned = self.pinned.clone().filter(|pinned| people.iter().any(|tile| tile.key == *pinned));
        let ordered: Vec<String> = self.order.iter().filter(|key| people.iter().any(|tile| tile.key == **key)).cloned().chain(people.iter().filter(|tile| !self.order.contains(&tile.key)).map(|tile| tile.key.clone())).collect();
        self.choose_one(&shares, pinned.as_deref(), &people, &ordered, now_ms)
    }

    fn choose_one(&mut self, shares: &[&str], pinned: Option<&str>, people: &[&Tile], ordered: &[String], now_ms: u64) -> Option<String> {
        let speaking = people.iter().filter(|tile| tile.speaking).map(|tile| tile.key.as_str());
        let active = self.active.update(speaking, |key| people.iter().any(|tile| tile.key == key), now_ms).map(str::to_string);
        self.current_share(shares)
            .map(str::to_string)
            .or_else(|| pinned.map(str::to_string))
            .or(active)
            .or_else(|| ordered.first().cloned())
    }

    /// Moves the most relevant of the people past the first `slots` into the place of the least relevant within
    /// them, as long as one outranks the other; everyone else keeps their place.
    fn promote(&mut self, people: &[&Tile], pinned: Option<&str>, slots: usize, now_ms: u64) {
        let rank = |key: &str| {
            let tile = people.iter().find(|tile| tile.key == key).expect("a person shown");
            let recent = tile.last_spoke_ms.is_some_and(|spoke| now_ms.saturating_sub(spoke) <= RECENT_SPEAKER_MS);
            let tier = match () {
                _ if tile.speaking => 0,
                _ if recent => 1,
                _ if tile.camera_on => 2,
                _ => 3,
            };
            (tier, std::cmp::Reverse(tile.last_spoke_ms.unwrap_or(0)))
        };
        loop {
            let positions: Vec<usize> = (0..self.order.len()).filter(|index| people.iter().any(|tile| tile.key == self.order[*index]) && pinned != Some(self.order[*index].as_str())).collect();
            if positions.len() <= slots {
                return;
            }
            let (inside, outside) = positions.split_at(slots);
            let Some(&weakest) = inside.iter().max_by_key(|index| rank(&self.order[**index])) else { return };
            let Some(&strongest) = outside.iter().min_by_key(|index| rank(&self.order[**index])) else { return };
            if rank(&self.order[strongest]).0 >= rank(&self.order[weakest]).0 {
                return;
            }
            self.order.swap(weakest, strongest);
        }
    }

    /// The layer each of the others' tiles asks for in this arrangement: the stage's and a few in the grid the best,
    /// more in the grid less, the strip's the least, and none for a tile not shown. A share in a window of its own
    /// asks for the best.
    pub fn layer(&self, arrangement: &Arrangement, key: &str) -> Layer {
        if self.is_popped_out(key) {
            return Layer::High;
        }
        match arrangement {
            Arrangement::Solo { other, .. } if other == key => if self.compact { Layer::Medium } else { Layer::High },
            Arrangement::Grid { tiles, .. } if tiles.iter().any(|tile| tile == key) => match arrangement.grid_cells() {
                0..=4 => Layer::High,
                5..=9 => Layer::Medium,
                _ => Layer::Low,
            },
            Arrangement::Stage { stage, .. } if stage == key => Layer::High,
            Arrangement::Stage { strip, .. } if strip.iter().any(|tile| tile == key) => Layer::Low,
            _ => Layer::Paused,
        }
    }
}

/// An item of a tile's menu ([`LayoutState::tile_menu`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileAction {
    /// Onto the stage, as a click puts it ([`LayoutState::click`]).
    PutOnStage,
    /// Off the stage again, back to the layout (a click on it does the same).
    BackToLayout,
    /// One's own tile hidden, to oneself ([`LayoutState::hide_own`]).
    HideMyVideo,
    /// A shared screen in a window of its own ([`LayoutState::pop_out`]).
    OpenInNewWindow,
    /// A person pinned for oneself, or unpinned ([`LayoutState::toggle_pin`]).
    PinForMe,
    Unpin,
}

impl TileAction {
    /// The item's words.
    pub fn label(self) -> &'static str {
        match self {
            // Translators: items of a tile's menu in a call: the stage is the large place in the middle of the call.
            Self::PutOnStage => tr("Put on Stage"),
            Self::BackToLayout => tr("Back to Layout"),
            Self::HideMyVideo => tr("Hide My Video"),
            Self::OpenInNewWindow => tr("Open in New Window"),
            // Translators: pinning a tile keeps it on the stage of the call, for oneself alone.
            Self::PinForMe => tr("Pin for Me"),
            Self::Unpin => tr("Unpin"),
        }
    }
}

/// Who started speaking last, of those who ever spoke.
fn speaker<'a>(tiles: impl Iterator<Item = &'a Tile>) -> Option<&'a Tile> {
    tiles.filter(|tile| tile.last_spoke_ms.is_some()).max_by_key(|tile| tile.last_spoke_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: (f64, f64) = (1200.0, 600.0);

    fn own() -> Tile {
        Tile::new("own", TileKind::Own)
    }

    fn person(key: &str) -> Tile {
        Tile::new(key, TileKind::Person)
    }

    fn screen(key: &str) -> Tile {
        Tile::new(key, TileKind::Screen)
    }

    fn people(count: usize) -> Vec<Tile> {
        std::iter::once(own()).chain((1..=count).map(|index| person(&format!("p{index:02}")))).collect()
    }

    fn arrange(state: &mut LayoutState, tiles: &[Tile]) -> Arrangement {
        state.arrange(tiles, 100_000, WIDE.0, WIDE.1, false)
    }

    fn grid(arrangement: &Arrangement) -> (Vec<String>, u32, usize, usize) {
        match arrangement {
            Arrangement::Grid { tiles, across, page, pages, .. } => (tiles.clone(), *across, *page, *pages),
            other => panic!("not a grid: {other:?}"),
        }
    }

    fn stage(arrangement: &Arrangement) -> (String, Vec<String>, StripSide) {
        match arrangement {
            Arrangement::Stage { stage, strip, side } => (stage.clone(), strip.clone(), *side),
            other => panic!("not a stage: {other:?}"),
        }
    }

    #[test]
    fn nobody_else_then_one_other_then_the_grid() {
        let mut state = LayoutState::default();
        assert_eq!(arrange(&mut state, &[own()]), Arrangement::Waiting { own: Some("own".into()) });
        assert_eq!(arrange(&mut state, &people(1)), Arrangement::Solo { other: "p01".into(), own: Some("own".into()) });
        let (tiles, across, _, pages) = grid(&arrange(&mut state, &people(2)));
        assert_eq!(tiles, ["own", "p01", "p02"]);
        assert_eq!((across, pages), (2, 1));
        assert_eq!(grid(&arrange(&mut state, &people(4))).1, 3, "five tiles, three across");
        assert_eq!(grid(&arrange(&mut state, &people(8))).1, 3, "nine tiles");
        assert_eq!(grid(&arrange(&mut state, &people(9))).1, 4, "ten tiles");
        assert_eq!(grid(&state.arrange(&people(9), 0, 400.0, 800.0, true)).1, 1, "a narrow window, one to a line");
        // Hiding one's own: in no corner either.
        state.hide_own = true;
        assert_eq!(arrange(&mut state, &people(1)), Arrangement::Solo { other: "p01".into(), own: None });
        assert_eq!(arrange(&mut state, &[own()]), Arrangement::Waiting { own: None });
    }

    #[test]
    fn the_chosen_layout_holds_whatever_the_number() {
        let mut state = LayoutState::default();
        for count in [2, 6, 12, 20] {
            assert!(matches!(arrange(&mut state, &people(count)), Arrangement::Grid { .. }), "{count}: the grid stays the grid");
        }
        state.choice = LayoutChoice::Speaker;
        for count in [2, 6, 12, 20] {
            let arrangement = arrange(&mut state, &people(count));
            let (on_stage, strip, _) = stage(&arrangement);
            assert_eq!(on_stage, "p01", "{count}: nobody spoke yet, the first");
            assert_eq!(strip.len(), count, "{count}: the rest and one's own in the strip");
            assert_eq!(strip[0], "own");
        }
    }

    #[test]
    fn the_speaker_view_follows_who_started_speaking_last_unless_pinned() {
        let mut state = LayoutState { choice: LayoutChoice::Speaker, ..Default::default() };
        let mut tiles = people(3);
        tiles[2].last_spoke_ms = Some(10);
        tiles[3].last_spoke_ms = Some(20);
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "p03");
        state.toggle_pin("p01");
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "p01", "the pinned person stays");
        state.toggle_pin("p01");
        assert_eq!(state.pinned(), None);
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "p03");
        // P pins who spoke last, and again unpins.
        assert!(state.pin_speaker(&tiles));
        assert_eq!(state.pinned(), Some("p03"));
        assert!(state.pin_speaker(&tiles));
        assert_eq!(state.pinned(), None);
        // One who left is neither pinned nor on the stage.
        state.toggle_pin("p03");
        tiles.pop();
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "p02");
        assert_eq!(state.pinned(), None);
    }

    #[test]
    fn a_pin_goes_first_in_the_grid() {
        let mut state = LayoutState::default();
        state.toggle_pin("p05");
        let (tiles, ..) = grid(&arrange(&mut state, &people(6)));
        assert_eq!(tiles, vec!["p05", "own", "p01", "p02", "p03", "p04", "p06"]);
    }

    #[test]
    fn a_share_takes_the_stage_and_the_layout_comes_back() {
        let mut state = LayoutState::default();
        let mut tiles = people(4);
        assert!(matches!(arrange(&mut state, &tiles), Arrangement::Grid { .. }));
        tiles.push(screen("screen:p02"));
        let arrangement = arrange(&mut state, &tiles);
        let (on_stage, strip, side) = stage(&arrangement);
        assert_eq!(on_stage, "screen:p02");
        assert_eq!(strip, vec!["own", "p01", "p02", "p03", "p04"]);
        assert_eq!(side, StripSide::Side, "a wide window: at the side");
        assert_eq!(state.choice, LayoutChoice::Grid, "the choice is untouched");
        tiles.pop();
        assert!(matches!(arrange(&mut state, &tiles), Arrangement::Grid { .. }), "the share ended: the grid again");
        // With one other too.
        let mut two = people(1);
        two.push(screen("screen:p01"));
        assert_eq!(stage(&arrange(&mut state, &two)).1, vec!["own", "p01"]);
    }

    #[test]
    fn a_click_puts_a_tile_on_the_stage_and_back() {
        let mut state = LayoutState::default();
        let mut tiles = people(4);
        state.click("p03");
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "p03");
        state.click("p03");
        assert!(matches!(arrange(&mut state, &tiles), Arrangement::Grid { .. }));
        // A person over the share, and back to the share.
        tiles.push(screen("screen:p02"));
        state.click("p01");
        let arrangement = arrange(&mut state, &tiles);
        let (on_stage, strip, _) = stage(&arrangement);
        assert_eq!(on_stage, "p01");
        assert_eq!(strip[..2], ["own", "screen:p02"], "the share waits first in the strip");
        assert!(state.back());
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p02");
        assert!(!state.back(), "nothing clicked");
        // A click on someone who then leaves is forgotten.
        state.click("p04");
        tiles.retain(|tile| tile.key != "p04");
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p02");
        assert_eq!(state.focused(), None);
    }

    #[test]
    fn several_shares_one_on_the_stage_and_the_others_to_go_through() {
        let mut state = LayoutState::default();
        let mut tiles = people(3);
        tiles.push(screen("screen:p01"));
        tiles.push(screen("screen:p02"));
        let arrangement = arrange(&mut state, &tiles);
        let (on_stage, strip, _) = stage(&arrangement);
        assert_eq!(on_stage, "screen:p02", "the newest");
        assert_eq!(strip[..2], ["own", "screen:p01"]);
        assert!(state.next_share(&tiles));
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p01");
        assert!(state.next_share(&tiles));
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p02");
        // From a person clicked onto the stage, back to the share that was there.
        state.click("p03");
        assert!(state.next_share(&tiles));
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p02");
        // The one gone to ends: the other one.
        assert!(state.next_share(&tiles));
        tiles.retain(|tile| tile.key != "screen:p01");
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p02");
        assert!(!state.next_share(&people(3)), "no share");
    }

    #[test]
    fn a_tiles_menu_offers_what_its_tile_can_do() {
        let mut state = LayoutState::default();
        let tiles = [own(), person("p01"), person("p02"), screen("screen:p02")];
        let shared = arrange(&mut state, &tiles);
        // The share is on the stage by the layout: nowhere to put it, only its window.
        assert_eq!(state.tile_menu(&shared, "screen:p02", TileKind::Screen), [TileAction::OpenInNewWindow]);
        assert_eq!(state.tile_menu(&shared, "p01", TileKind::Person), [TileAction::PutOnStage, TileAction::PinForMe]);
        assert_eq!(state.tile_menu(&shared, "own", TileKind::Own), [TileAction::PutOnStage, TileAction::HideMyVideo]);
        state.click("p01");
        state.toggle_pin("p01");
        let clicked = arrange(&mut state, &tiles);
        assert_eq!(state.tile_menu(&clicked, "p01", TileKind::Person), [TileAction::BackToLayout, TileAction::Unpin]);
        assert_eq!(TileAction::Unpin.label(), "Unpin");
        assert_eq!(TileAction::OpenInNewWindow.label(), "Open in New Window");
    }

    #[test]
    fn a_share_in_a_window_of_its_own_leaves_the_stage() {
        let mut state = LayoutState::default();
        let mut tiles = people(3);
        tiles.push(screen("screen:p01"));
        state.pop_out("screen:p01", true);
        let arrangement = arrange(&mut state, &tiles);
        assert!(matches!(arrangement, Arrangement::Grid { .. }));
        assert_eq!(state.layer(&arrangement, "screen:p01"), Layer::High, "its window shows it large");
        state.pop_out("screen:p01", false);
        assert_eq!(stage(&arrange(&mut state, &tiles)).0, "screen:p01");
    }

    #[test]
    fn participants_without_video_can_be_hidden() {
        let mut state = LayoutState { hide_without_video: true, ..Default::default() };
        let mut tiles = people(4);
        tiles[2].camera_on = false;
        tiles[4].camera_on = false;
        assert_eq!(grid(&arrange(&mut state, &tiles)).0, vec!["own", "p01", "p03"]);
        // A pinned person shows all the same.
        state.toggle_pin("p04");
        assert_eq!(grid(&arrange(&mut state, &tiles)).0, vec!["p04", "own", "p01", "p03"]);
        // Everyone without video: one's own alone, rather than the waiting page.
        state.toggle_pin("p04");
        for tile in &mut tiles[1..] {
            tile.camera_on = false;
        }
        assert_eq!(grid(&arrange(&mut state, &tiles)).0, vec!["own"]);
        state.hide_own = true;
        assert_eq!(grid(&arrange(&mut state, &tiles)).0, Vec::<&str>::new());
    }

    #[test]
    fn a_big_grid_has_pages_of_sixteen() {
        let mut state = LayoutState::default();
        let tiles = people(20);
        let (first, across, page, pages) = grid(&arrange(&mut state, &tiles));
        assert_eq!((first.len(), across, page, pages), (16, 4, 0, 2));
        assert_eq!(first[0], "own");
        assert!(state.turn_page(true, pages));
        let second_page = arrange(&mut state, &tiles);
        let (second, across, page, _) = grid(&second_page);
        // The last page keeps the first page's size: four across, laid out for sixteen, its video as small.
        assert_eq!((second.len(), across, page, second_page.grid_cells()), (5, 4, 1, 16));
        assert_eq!(state.layer(&second_page, "p20"), Layer::Low);
        assert_eq!(second[0], "p16");
        assert!(!state.turn_page(true, pages), "no third page");
        // Fewer people: the page follows, laid out for those on it.
        let one_page = arrange(&mut state, &people(10));
        assert_eq!((grid(&one_page).1, grid(&one_page).2, one_page.grid_cells()), (4, 0, 11));
        assert!(!state.turn_page(false, 1));
    }

    #[test]
    fn a_smaller_page_size_pages_fewer_people() {
        let mut state = LayoutState { page_size: 4, ..LayoutState::default() };
        let tiles = people(5);
        let first = arrange(&mut state, &tiles);
        assert_eq!((grid(&first).0.len(), grid(&first).1, grid(&first).3, first.grid_cells()), (4, 2, 2, 4));
        assert!(state.turn_page(true, 2));
        let second = arrange(&mut state, &tiles);
        assert_eq!((grid(&second).0.len(), grid(&second).2, second.grid_cells()), (2, 1, 4), "the last page keeps the first's size");
        // Never more than a full page's sixteen.
        assert_eq!(LayoutState { page_size: 40, ..LayoutState::default() }.page_size(), PAGE_SIZE);
    }

    #[test]
    fn the_first_page_takes_in_who_speaks_and_otherwise_stays_still() {
        let mut state = LayoutState::default();
        let mut tiles = people(20);
        for tile in &mut tiles[1..] {
            tile.camera_on = false;
        }
        let has = |page: &[String], key: &str| page.iter().any(|shown| shown == key);
        let changed = |before: &[String], after: &[String]| after.iter().filter(|key| !before.contains(key)).count();
        let first = grid(&arrange(&mut state, &tiles)).0;
        // A camera on beyond the first page comes in, in the place of the last one without; nobody else moves.
        tiles[18].camera_on = true;
        let now = grid(&arrange(&mut state, &tiles)).0;
        assert!(has(&now, "p18"));
        assert_eq!(changed(&first, &now), 1);
        assert_eq!(now[..15], first[..15], "the others keep their places");
        // Someone speaking comes in over a camera that is on and silent.
        tiles[20].speaking = true;
        tiles[20].last_spoke_ms = Some(99_000);
        let now = grid(&arrange(&mut state, &tiles)).0;
        assert!(has(&now, "p20") && has(&now, "p18"));
        // They stop: they stay, as a recent speaker, and nobody moves.
        tiles[20].speaking = false;
        let before = grid(&arrange(&mut state, &tiles)).0;
        let after = grid(&state.arrange(&tiles, 120_000, WIDE.0, WIDE.1, false)).0;
        assert_eq!(after, before);
        // Long after, a camera that comes on takes the place of one who never spoke, not theirs.
        tiles[19].camera_on = true;
        let later = grid(&state.arrange(&tiles, 200_000, WIDE.0, WIDE.1, false)).0;
        assert!(has(&later, "p19") && has(&later, "p20") && has(&later, "p18"));
        assert_eq!(changed(&before, &later), 1);
    }

    #[test]
    fn the_strip_goes_where_the_stage_is_larger() {
        assert_eq!(strip_side(StripPlacement::Auto, 900.0, 480.0), StripSide::Side);
        assert_eq!(strip_side(StripPlacement::Auto, 600.0, 700.0), StripSide::Below);
        assert_eq!(strip_side(StripPlacement::Auto, 1600.0, 900.0), StripSide::Side);
        assert_eq!(strip_side(StripPlacement::Auto, 0.0, 0.0), StripSide::Below);
        assert_eq!(strip_side(StripPlacement::Side, 600.0, 700.0), StripSide::Side);
        assert_eq!(strip_side(StripPlacement::Below, 1600.0, 900.0), StripSide::Below);
        let mut state = LayoutState { strip: StripPlacement::Auto, ..Default::default() };
        let mut tiles = people(3);
        tiles.push(screen("screen:p01"));
        assert_eq!(stage(&state.arrange(&tiles, 0, 500.0, 800.0, true)).2, StripSide::Below);
        for placement in [StripPlacement::Auto, StripPlacement::Side, StripPlacement::Below] {
            assert_eq!(StripPlacement::parse(placement.key()), placement);
        }
        assert_eq!(StripPlacement::parse("anything"), StripPlacement::Auto);
    }

    #[test]
    fn each_tile_asks_for_the_layer_it_needs() {
        let mut state = LayoutState::default();
        let tiles = people(3);
        let arrangement = arrange(&mut state, &tiles);
        assert_eq!(state.layer(&arrangement, "p01"), Layer::High, "four tiles");
        let tiles = people(8);
        let arrangement = arrange(&mut state, &tiles);
        assert_eq!(state.layer(&arrangement, "p01"), Layer::Medium, "nine tiles");
        let tiles = people(20);
        let arrangement = arrange(&mut state, &tiles);
        assert_eq!(state.layer(&arrangement, "p01"), Layer::Low, "a full page");
        assert_eq!(state.layer(&arrangement, "p20"), Layer::Paused, "on the next page");
        state.click("p20");
        let arrangement = arrange(&mut state, &tiles);
        assert_eq!(state.layer(&arrangement, "p20"), Layer::High, "on the stage");
        assert_eq!(state.layer(&arrangement, "p01"), Layer::Low, "in the strip");
        assert_eq!(Layer::High.simulcast(), Some((2, 2)));
        assert_eq!(Layer::Paused.simulcast(), None);
        assert!(arrangement.shows("own") && arrangement.shows("p20") && !arrangement.shows("nobody"));
    }

    #[test]
    fn compact_shows_one_tile() {
        let mut state = LayoutState { compact: true, ..Default::default() };
        let mut tiles = people(4);
        assert_eq!(arrange(&mut state, &tiles), Arrangement::Solo { other: "p01".into(), own: None });
        // P03 speaks: on the stage once they have spoken a second and a half.
        tiles[3].speaking = true;
        let at = |state: &mut LayoutState, tiles: &[Tile], now_ms| state.arrange(tiles, now_ms, WIDE.0, WIDE.1, false);
        assert_eq!(at(&mut state, &tiles, 100_000), Arrangement::Solo { other: "p01".into(), own: None });
        assert_eq!(at(&mut state, &tiles, 101_500), Arrangement::Solo { other: "p03".into(), own: None });
        tiles[3].speaking = false;
        assert_eq!(at(&mut state, &tiles, 102_000), Arrangement::Solo { other: "p03".into(), own: None }, "the last speaker stays");
        assert_eq!(state.mini_stage(&tiles, 102_500).as_deref(), Some("p03"));
        state.toggle_pin("p02");
        assert_eq!(arrange(&mut state, &tiles), Arrangement::Solo { other: "p02".into(), own: None });
        tiles.push(screen("screen:p01"));
        assert_eq!(arrange(&mut state, &tiles), Arrangement::Solo { other: "screen:p01".into(), own: None });
        let arrangement = arrange(&mut state, &tiles);
        assert_eq!(state.layer(&arrangement, "screen:p01"), Layer::Medium);
        state.compact = false;
        assert!(matches!(arrange(&mut state, &tiles), Arrangement::Stage { .. }));
        // Nobody else: waiting, as ever.
        state.compact = true;
        assert_eq!(arrange(&mut state, &[own()]), Arrangement::Waiting { own: Some("own".into()) });
    }

    #[test]
    fn a_conversations_layout_is_remembered() {
        let remembered = Remembered { layout: LayoutChoice::Speaker, hide_without_video: true };
        let text = serde_json::to_string(&remembered).unwrap();
        assert_eq!(text, r#"{"layout":"speaker","hideWithoutVideo":true}"#);
        assert_eq!(serde_json::from_str::<Remembered>(&text).unwrap(), remembered);
        assert_eq!(serde_json::from_str::<Remembered>("{}").unwrap(), Remembered::default());
        let state = LayoutState::new(remembered, StripPlacement::Below);
        assert_eq!((state.choice, state.hide_without_video, state.strip), (LayoutChoice::Speaker, true, StripPlacement::Below));
        assert_eq!(state.remembered(), remembered);
        assert_eq!(LayoutChoice::parse("speaker"), Some(LayoutChoice::Speaker));
        assert_eq!(LayoutChoice::Grid.other(), LayoutChoice::Speaker);
    }
}

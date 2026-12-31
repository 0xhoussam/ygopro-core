//! Fork extension (md A42): a pick of a resolving effect that finds no card.
//!
//! The original then opens a box with one button ("There is no applicable card in the Deck."). Here the player is asked
//! `MSG_SELECT_OPTION` with one option whose description is `1 << 62 | places << 16 | text`, and the client decides
//! whether that card opens the box. A pick finds nothing in `Duel.SelectMatchingCard`, or in a script that says so
//! (`Duel.MdNothing`), or in an operation that looks at its cards itself and gives up when there are too few: how many
//! such a card needs is told once per duel (`Duel.MdPickRule`).

use std::collections::{BTreeSet, HashMap};

use crate::api::Duel;
use crate::ids::{CardId, EffectId, GroupId};
use crate::types::constants as c;
use crate::types::{Location, Player};

/// `HINTMSG_ATOHAND`, `HINTMSG_SPSUMMON`, `HINTMSG_POSCHANGE` of the card scripts.
const TO_HAND: i64 = 506;
const SPSUMMON: i64 = 509;
const POSCHANGE: i64 = 528;
/// Blue-Eyes Spirit Dragon's lock: no two monsters are Special Summoned at once.
const ONE_AT_A_TIME: u32 = 59_822_133;

/// `CATEGORY_SPECIAL_SUMMON`.
const SPECIAL_SUMMONS: u64 = 0x200;

const DECK: u16 = c::LOCATION_DECK as u16;
const HAND: u16 = c::LOCATION_HAND as u16;

/// What an operation that counts the cards of its pick itself needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PickRule {
    /// How many cards; 0: the effect's label.
    pub(crate) need: u32,
    /// The pick's `HINTMSG_*`; -1: by the effect's category; below: the text itself, negated.
    pub(crate) hint: i64,
    pub(crate) how: Counting,
    /// The cards are in the GY or banished, not in the Deck, hand or Extra Deck.
    pub(crate) gone: bool,
    /// Only while there are zones for as many monsters.
    pub(crate) zones: bool,
}

/// How [`PickRule::need`] is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counting {
    /// The cards found last.
    Cards,
    /// Their different names.
    Names,
    /// The smallest of several searches.
    Each,
}

/// The operation of a card with a [`PickRule`] while it runs.
#[derive(Debug)]
struct Watch {
    effect: EffectId,
    player: u8,
    rule: PickRule,
    /// What it has found, and where.
    count: Option<(usize, u16)>,
    /// The box is open; the operation itself has ended.
    ended: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Picks {
    rules: HashMap<u32, PickRule>,
    /// The last `HINT_SELECTMSG`, until a `Duel.SelectMatchingCard` takes it.
    pub(crate) hint: i64,
    /// Innermost last.
    watched: Vec<Watch>,
}

impl Duel {
    pub(crate) fn md_pick_rule(&mut self, code: u32, rule: PickRule) {
        self.core.picks.rules.insert(code, rule);
    }

    /// A card search of a script: `group` is what it made, `found` how many it found.
    pub(crate) fn note_search(
        &mut self,
        player: u8,
        places: u16,
        found: usize,
        group: Option<&[CardId]>,
    ) {
        let Some(w) = self.core.picks.watched.last() else {
            return;
        };
        let watched = if w.rule.gone {
            (c::LOCATION_GRAVE | c::LOCATION_REMOVED) as u16
        } else {
            DECK | HAND | c::LOCATION_EXTRA as u16
        };
        if w.player != player || places & watched == 0 {
            return;
        }
        let (how, before) = (w.rule.how, w.count);
        let found = match (how, group, before) {
            (Counting::Names, Some(cards), _) => cards
                .iter()
                .map(|&k| self.script_card_get_code(k))
                .collect::<BTreeSet<_>>()
                .len(),
            (Counting::Each, _, Some((n, _))) => found.min(n),
            _ => found,
        };
        if let Some(w) = self.core.picks.watched.last_mut() {
            w.count = Some((found, places));
        }
    }

    /// The searched player and places of a group `Duel.GetMatchingGroup` made.
    pub(crate) fn group_searched(&self, group: GroupId) -> Option<(u8, u16)> {
        self.groups.get(group.0 as usize)?.searched
    }

    pub(crate) fn mark_searched(&mut self, group: GroupId, player: u8, places: u16) {
        if let Some(g) = self.groups.get_mut(group.0 as usize) {
            g.searched = Some((player, places));
        }
    }

    /// The box for a pick of `player` in `places` that found nothing, asked under `hint`: true if there is one to answer.
    pub(crate) fn nothing_to_pick(&mut self, player: u8, places: u16, hint: i64) -> bool {
        if let Some(w) = self.core.picks.watched.last_mut() {
            w.count = None;
        }
        let Some(p) = Player::from_id(player) else {
            return false;
        };
        if !self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            return false;
        }
        let (from, text) = if hint < -1 {
            (places, -hint)
        } else {
            if !self.core.chains.chain_solving {
                return false;
            }
            // an empty Deck or hand is plain to see
            let list = &self.field.players[usize::from(player)];
            let mut from = places;
            if list.main.is_empty() {
                from &= !DECK;
            }
            if list.hand.is_empty() {
                from &= !HAND;
            }
            match hint {
                SPSUMMON => (places, 290),
                POSCHANGE if places == Location::MZONE.bits() as u16 => (places, 22),
                TO_HAND if from & DECK != 0 => (from, 21),
                _ if from & DECK != 0 => (from, 13),
                _ if from & HAND != 0 => (from, 339),
                _ => return false,
            }
        };
        self.tell_asker();
        self.start_select_option(
            p.id(),
            vec![1 << 62 | u64::from(from) << 16 | text.unsigned_abs()],
        );
        true
    }

    /// `effect`'s operation begins.
    pub(crate) fn watch_picks(&mut self, effect: EffectId, player: u8) {
        if self.core.picks.rules.is_empty() {
            return;
        }
        let owner = self.effects[effect.0 as usize].owner;
        let Some(code) = owner.map(|k| self.original_code(k)) else {
            return;
        };
        if let Some(&rule) = self.core.picks.rules.get(&code) {
            let mut rule = rule;
            let e = &self.effects[effect.0 as usize];
            if rule.need == 0 {
                let label = e.label.first().copied().unwrap_or(0);
                rule.need = u32::try_from(label).unwrap_or(0);
            }
            if rule.hint == -1 {
                let summons = e.category & SPECIAL_SUMMONS != 0;
                rule.hint = if summons { SPSUMMON } else { TO_HAND };
            }
            self.core.picks.watched.push(Watch {
                effect,
                player,
                rule,
                count: None,
                ended: false,
            });
        }
    }

    /// Whether `effect`'s operation has ended and only its box was open.
    pub(crate) fn picks_answered(&mut self, effect: EffectId) -> bool {
        let answered =
            matches!(self.core.picks.watched.last(), Some(w) if w.ended && w.effect == effect);
        if answered {
            self.core.picks.watched.pop();
        }
        answered
    }

    /// `effect`'s operation has ended: true if it opens the box first.
    pub(crate) fn picks_ended(&mut self, effect: EffectId) -> bool {
        let Some(w) = self.core.picks.watched.pop_if(|w| w.effect == effect) else {
            return false;
        };
        let Some((_, from)) = w.count.filter(|n| n.0 < w.rule.need as usize) else {
            return false;
        };
        if w.rule.zones {
            let free = self
                .script_useable_count(
                    w.player,
                    c::LOCATION_MZONE as u8,
                    self.reason_player(),
                    crate::zones::LOCATION_REASON_TOFIELD,
                    0xff,
                )
                .0;
            if i64::from(free) < i64::from(w.rule.need)
                || w.rule.need > 1
                    && self
                        .player_affected_by_effect(w.player, ONE_AT_A_TIME)
                        .is_some()
            {
                return false;
            }
        }
        if !self.nothing_to_pick(w.player, from, w.rule.hint) {
            return false;
        }
        self.core.picks.watched.push(Watch { ended: true, ..w });
        true
    }
}

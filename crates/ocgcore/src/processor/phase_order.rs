//! Fork extension (md A46): the windows and the waiting effects of a phase, in the original's order.
//!
//! Upstream lists the effects that wait for a phase ("during the End Phase", ...) beside the fast effects of the
//! player's window: a pass declines them all. In the original (duel.dll 0x1805E8530 End Phase, 0x1805EF590 Standby Phase,
//! 0x1805C6240 and 0x1805DE4D0 start and end of the Battle Phase) the two are apart:
//!
//! 1. both players get a window for fast effects, the turn player first, again after each chain;
//! 2. the waiting effects come one at a time, the turn player's first, in the order of a list of cards
//!    (`Duel.MdPhaseOrder`). One that must be used starts its chain, another is asked about on its own. A no goes on with
//!    the next one, anything that happens goes back to 1. Each is offered until the player says no, and a no to the effect in
//!    the GY of some cards (`Duel.MdDeclinedByCard`, md A60) counts for the player's other copies there too;
//! 3. in the End Phase, the hand limit; after a discard, 2 again.
//!
//! An effect "at the start of" a phase comes before the first window ([`START`], md A80).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::api::Duel;
use crate::chain::Chain;
use crate::ids::EffectId;
use crate::processor::{Flow, PhaseStep, Unit};
use crate::types::constants as c;
use crate::types::Player;

/// Added to the phase of `Duel.MdPhaseOrder`: the cards whose waiting effect comes at the start of it, before the windows.
const START: u32 = 0x1_0000;

/// Where a `Unit::PhaseEvent` is, in a duel with `DUEL_MD_CHAIN_EFFECT`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct PhaseAsk {
    /// The windows are over: the waiting effects come.
    waiting: bool,
    /// The effects at the start of the phase were looked for.
    started: bool,
    /// Only those come ([`START`]).
    start: bool,
    /// The effects the player declined and the ones that had to be used, with the field id of their card (a card that comes back is a new one).
    asked: Vec<(EffectId, u32)>,
    /// The cards of `Duel.MdDeclinedByCard` whose effect in the GY a player declined.
    declined: Vec<(Player, u32)>,
}

impl PhaseAsk {
    /// Something happened: the windows again.
    pub(crate) fn windows(&mut self) {
        self.waiting = false;
        self.start = false;
    }

    /// The phase begins: first the effects at the start of it.
    pub(crate) fn begin(&mut self) {
        if !std::mem::replace(&mut self.started, true) {
            self.waiting = true;
            self.start = true;
        }
    }

    /// Both players passed, or the turn player discarded: the waiting effects.
    pub(crate) fn effects(&mut self) {
        self.waiting = true;
    }

    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting
    }
}

/// `Duel.MdPhaseOrder`: the place of a card's waiting effect in a phase.
pub(crate) type PhaseOrder = HashMap<(u32, u32), u16>;

/// `Duel.MdDeclinedByCard`: a no to the effect in the GY of one of these cards counts for every copy.
pub(crate) type DeclinedByCard = HashSet<u32>;

/// `Duel.MdForeign`: the cards the original does not have; `None` until told.
pub(crate) type Foreign = Option<HashSet<u32>>;

/// An effect that waits for the phase.
struct Waiting {
    effect: EffectId,
    /// The player may decline it.
    optional: bool,
    /// It starts a chain (else it just applies).
    trigger: bool,
}

impl Duel {
    pub(crate) fn md_phase_order(&mut self, phase: u32, places: &[Vec<u32>]) {
        for (place, codes) in (0..).zip(places) {
            for &code in codes {
                // a card listed twice waits at its first place
                (self.core.phase_order.entry((phase, code))).or_insert(place);
            }
        }
    }

    pub(crate) fn md_declined_by_card(&mut self, codes: &[u32]) {
        self.core.declined_by_card.extend(codes);
    }

    pub(crate) fn md_foreign(&mut self, codes: &[u32]) {
        (self.core.foreign.get_or_insert_default()).extend(codes);
    }

    /// Fork (md A64): an optional effect of a card that the original has, but does not list for the phase, does not wait:
    /// it is offered in the player's window, with the fast effects.
    pub(crate) fn in_phase_window(&self, phase: u32, effect: EffectId) -> bool {
        let Some(foreign) = &self.core.foreign else {
            return false;
        };
        let data = &self.cards[self.handler_of(effect).0 as usize].data;
        [data.code, data.alias].iter().all(|&code| {
            !foreign.contains(&code)
                && !self.core.phase_order.contains_key(&(phase, code))
                && !self.core.phase_order.contains_key(&(phase | START, code))
        })
    }

    /// Whether `effect` is one "at the start of" the phase.
    fn at_start(&self, phase: u32, effect: EffectId) -> bool {
        let data = &self.cards[self.handler_of(effect).0 as usize].data;
        [data.code, data.alias]
            .iter()
            .any(|&code| self.core.phase_order.contains_key(&(phase | START, code)))
    }

    /// The card of a waiting effect in the GY, if a no to it counts for every copy.
    fn declined_as(&self, effect: EffectId) -> Option<u32> {
        let card = &self.cards[self.handler_of(effect).0 as usize];
        let listed = |code: &u32| self.core.declined_by_card.contains(code);
        (u64::from(card.location) == c::LOCATION_GRAVE)
            .then_some([card.data.code, card.data.alias])?
            .into_iter()
            .find(listed)
    }

    /// The player said no to the waiting effect just offered.
    pub(crate) fn waiting_declined(&self, is_opponent: bool, ask: &mut PhaseAsk) {
        let tp = self.infos.turn_player;
        let player = if is_opponent { tp.opponent() } else { tp };
        let offered = self.core.chains.select_chains[0].triggering_effect;
        ask.asked.push(self.asked_key(offered));
        if let Some(code) = self.declined_as(offered) {
            ask.declined.push((player, code));
        }
    }

    /// The effects of `player` that wait for `phase`, or with `start` only those at the start of it. The conditions of
    /// the others are not looked at then.
    fn waiting_effects(&mut self, phase: u32, player: Player, start: bool) -> Vec<Waiting> {
        let event = self.core.triggers.nil_event.event_code;
        let nil_event = self.core.triggers.nil_event.clone();
        let mut out = Vec::new();
        let triggers = [
            (self.field.effects.trigger_f.range(event), false),
            (self.field.effects.trigger_o.range(event), true),
        ];
        for (effects, optional) in triggers {
            for effect in effects {
                // None is offered after the discard down to the hand limit, as upstream.
                if optional
                    && (self.core.adjust.hand_adjusted || self.in_phase_window(phase, effect))
                    || start && !self.at_start(phase, effect)
                {
                    continue;
                }
                self.effect_set_activate_location(effect);
                if self.effect_is_activateable(effect, player.id(), &nil_event, [false; 5]) {
                    out.push(Waiting {
                        effect,
                        optional,
                        trigger: true,
                    });
                }
            }
        }
        let applied: Vec<EffectId> = self.field.effects.continuous.range(event);
        for effect in applied {
            if (!start || self.at_start(phase, effect))
                && self.effect_handler_player(effect) == player.id()
                && self.effect_is_activateable(effect, player.id(), &nil_event, [false; 5])
            {
                out.push(Waiting {
                    effect,
                    optional: false,
                    trigger: false,
                });
            }
        }
        let ending = self.control_ending(phase, player);
        for effect in ending {
            if start && !self.at_start(phase, effect) {
                continue;
            }
            out.push(Waiting {
                effect,
                optional: false,
                trigger: false,
            });
        }
        out
    }

    /// The place of a waiting effect of one player. An effect of a card the list does not name comes after it, those
    /// that just apply last; then the effects of one card by where their copies are. One that is no longer on its card
    /// ("return it during the Standby Phase") goes by when it was made, whichever copy made it.
    fn waiting_place(&self, phase: u32, w: &Waiting) -> (u32, Reverse<bool>, u8, u32, EffectId) {
        let handler = self.handler_of(w.effect);
        let card = &self.cards[handler.0 as usize];
        let place = |code: u32| self.core.phase_order.get(&(phase, code)).copied();
        let place = place(card.data.code).or_else(|| place(card.data.alias));
        let lingering = !w.trigger
            && self.effects[w.effect.0 as usize].flag[0] & crate::effects::FLAG_FIELD_ONLY != 0;
        let (location, sequence) = if lingering {
            (0, 0)
        } else {
            (card.location.trailing_zeros() as u8, card.sequence)
        };
        (
            place.map_or(u32::MAX, u32::from),
            Reverse(w.trigger),
            location,
            sequence,
            w.effect,
        )
    }

    fn asked_key(&self, effect: EffectId) -> (EffectId, u32) {
        let handler = self.handler_of(effect);
        (effect, self.cards[handler.0 as usize].fieldid_r)
    }

    /// The next waiting effect of the phase, or on to its end.
    pub(crate) fn next_waiting(
        &mut self,
        phase: u32,
        is_opponent: &mut bool,
        ask: &mut PhaseAsk,
    ) -> Flow {
        let tp = self.infos.turn_player;
        for player in [tp, tp.opponent()] {
            let mut waiting = self.waiting_effects(phase, player, ask.start);
            waiting.retain(|w| {
                let declined = |code| ask.declined.contains(&(player, code));
                !w.trigger
                    || !(ask.asked.contains(&self.asked_key(w.effect))
                        || self.declined_as(w.effect).is_some_and(declined))
            });
            let Some(next) = waiting
                .into_iter()
                .min_by_key(|w| self.waiting_place(phase, w))
            else {
                continue;
            };
            *is_opponent = player != tp;
            self.effects[next.effect.0 as usize].id = self.field.next_field_id();
            self.core.chains.select_chains = vec![Chain::new(next.effect)];
            // One the player uses is offered again, as long as it can be used: "each of these effects once per turn".
            if next.trigger && !next.optional {
                ask.asked.push(self.asked_key(next.effect));
            }
            if !next.optional {
                self.set_returns_i32(0);
                return Flow::goto(PhaseStep::Ask);
            }
            self.proc.emplace(Unit::SelectEffectYesNo {
                player,
                description: 0,
                card: self.handler_of(next.effect),
                effect: Some(next.effect),
            });
            return Flow::Next;
        }
        if ask.start {
            ask.windows();
            *is_opponent = false;
            return Flow::Restart;
        }
        Flow::goto(PhaseStep::CheckEnd)
    }

    /// Tells that an effect of `player` waits for the phase whose window opens. One the player declined still counts.
    pub(crate) fn tell_waiting(&mut self, phase: u32, player: Player, ask: &PhaseAsk) {
        let waits = (self.waiting_effects(phase, player, false).iter())
            .any(|w| w.optional || !w.trigger || !ask.asked.contains(&self.asked_key(w.effect)));
        if waits {
            emit!(self, |w| {
                w.u8(c::MSG_PHASE_WAITING as u8).u8(player.id());
            });
        }
    }
}

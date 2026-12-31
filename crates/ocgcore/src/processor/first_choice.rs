//! Fork extension (md A40): the choice an activation opens with, asked before it.
//!
//! The original asks "Use which effect?" before a card is activated, with the options that cannot be used closed and a
//! way back. The scripts ask while the effect is being activated (its cost or target function). So when a player picks
//! an effect, its cost and target functions are run up to their first `Duel.SelectOption`, with only the script
//! functions that change nothing allowed (`read_only`); what they may write (the links of the chain, labels,
//! categories and properties) is put back. The options found are asked with `MSG_SELECT_FIRST`, and the activation's own
//! `Duel.SelectOption` then takes the answer. A function that does anything else first keeps its question where it is.

use crate::api::Duel;
use crate::ids::EffectId;
use crate::types::constants as c;
use crate::types::Player;

/// The choice asked first and its answer.
#[derive(Debug, Default)]
pub(crate) struct FirstChoice {
    /// A read-only run is looking for the choice of this player.
    looker: u8,
    /// Whether that run is on: no message is sent meanwhile.
    pub(crate) looking: bool,
    /// The options the run found.
    found: Option<Vec<(u64, bool)>>,
    /// `Duel.MdOptions`: every option of the next `Duel.SelectOption`.
    all: Vec<(u64, bool)>,
    /// The question on screen.
    asked: Option<Asked>,
    /// The option chosen for the effect being activated.
    answer: Option<(EffectId, u8, u64)>,
}

impl FirstChoice {
    /// The effect is activated: an answer it did not take is void.
    pub(crate) fn forget(&mut self) {
        self.answer = None;
    }
}

#[derive(Debug)]
struct Asked {
    /// The answer to the prompt that picked the effect.
    reply: Vec<u8>,
    effect: EffectId,
    player: u8,
    options: Vec<(u64, bool)>,
}

/// What an answer to `MSG_SELECT_FIRST` does.
pub(crate) enum FirstAnswer {
    /// Ask the prompt before again.
    Back,
    /// Activate the effect.
    Go,
    /// Not an answer: wait for another.
    Retry,
}

impl Duel {
    /// Asks the choice that option `chain` of the prompt opens with, if it has one. The prompt's answer is kept.
    pub(crate) fn ask_first(&mut self, player: Player, chain: usize) -> bool {
        self.core.first.answer = None;
        if !self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            return false;
        }
        let Some(options) = self.first_choice(player, chain) else {
            return false;
        };
        let effect = self.core.chains.select_chains[chain].triggering_effect;
        let Some(handler) = self.effect_get_handler(effect) else {
            return false;
        };
        let cards = &self.cards;
        emit!(self, |w| {
            let card = &cards[handler.0 as usize];
            w.u8(c::MSG_SELECT_FIRST as u8).u8(player.id());
            w.u32(card.data.code);
            card.write_info_location(w);
            w.u8(options.len() as u8);
            for &(description, open) in &options {
                w.u64(description).u8(u8::from(open));
            }
        });
        self.core.first.asked = Some(Asked {
            reply: self.returns.clone(),
            effect,
            player: player.id(),
            options,
        });
        true
    }

    /// Takes the answer to the question on screen, if there is one, and puts the prompt's own answer back.
    pub(crate) fn first_answered(&mut self) -> Option<FirstAnswer> {
        let asked = self.core.first.asked.take()?;
        let r = self.returns_i32();
        if r == c::ASK_BACK {
            return Some(FirstAnswer::Back);
        }
        if r != c::ASK_LATER {
            let open = usize::try_from(r).ok().and_then(|i| asked.options.get(i));
            let Some(&(description, true)) = open else {
                self.core.first.asked = Some(asked);
                emit!(self, |w| {
                    w.u8(c::MSG_RETRY as u8);
                });
                return Some(FirstAnswer::Retry);
            };
            self.core.first.answer = Some((asked.effect, asked.player, description));
        }
        self.returns = asked.reply;
        Some(FirstAnswer::Go)
    }

    /// The options of the first `Duel.SelectOption` that activating option `chain` comes to, if nothing is done before it.
    fn first_choice(&mut self, player: Player, chain: usize) -> Option<Vec<(u64, bool)>> {
        let mut link = self.core.chains.select_chains.get(chain)?.clone();
        let effect = link.triggering_effect;
        let handler = self.effect_get_handler(effect)?;
        let (cost, target) = {
            let d = &self.effects[effect.0 as usize];
            (d.cost, d.target)
        };
        let functions: Vec<i32> = [cost, target].into_iter().filter(|&f| f != 0).collect();
        if functions.is_empty() || functions.iter().any(|&f| self.lua_ref.is_suspended(f)) {
            return None;
        }

        let links = self.core.chains.current_chain.clone();
        let written: Vec<_> = self
            .effects
            .iter()
            .map(|e| (e.label.clone(), e.category, e.flag))
            .collect();
        let reason = (self.core.reason_effect, self.core.reason_player);

        // The functions run as on the chain.
        self.chain_set_triggering_state(&mut link, handler);
        link.triggering_player = player.id();
        link.chain_count = u8::try_from(links.len())
            .unwrap_or(u8::MAX)
            .saturating_add(1);
        let evt = link.evt.clone();
        self.core.chains.current_chain.push(link);
        self.core.reason_effect = Some(effect);
        self.core.reason_player = player.id();
        self.core.first.looker = player.id();
        self.core.first.looking = true;
        self.lua_ref.set_read_only(true);
        let mut found = None;
        for f in functions {
            self.core.first.found = None;
            self.call_effect_function(f, effect, player.id(), &evt, true, 0);
            let refused = self.lua_ref.set_read_only(true);
            found = self.core.first.found.take();
            if refused {
                found = None;
            }
            if found.is_some() {
                break;
            }
        }
        self.lua_ref.set_read_only(false);
        self.core.first.looking = false;
        self.core.first.all.clear();

        (self.core.reason_effect, self.core.reason_player) = reason;
        self.core.chains.current_chain = links;
        for (e, (label, category, flag)) in self.effects.iter_mut().zip(written) {
            (e.label, e.category, e.flag) = (label, category, flag);
        }
        found
    }

    /// `Duel.SelectOption` in a read-only run: notes its options. False outside one.
    pub(crate) fn note_first_choice(&mut self, player: u8, options: &[u64]) -> bool {
        let first = &mut self.core.first;
        let all = std::mem::take(&mut first.all);
        if !first.looking {
            return false;
        }
        if player == first.looker && !options.is_empty() {
            let same = all
                .iter()
                .filter(|o| o.1)
                .map(|o| o.0)
                .eq(options.iter().copied());
            first.found = Some(if same {
                all
            } else {
                options.iter().map(|&o| (o, true)).collect()
            });
        }
        true
    }

    /// `Duel.SelectOption` of the effect whose choice was asked first: takes the answer if it is offered.
    pub(crate) fn take_first_answer(&mut self, player: u8, options: &[u64]) -> bool {
        let Some((effect, asked, description)) = self.core.first.answer else {
            return false;
        };
        if self.core.reason_effect != Some(effect) || player != asked {
            return false;
        }
        self.core.first.answer = None;
        let Some(at) = options.iter().position(|&o| o == description) else {
            return false;
        };
        self.core.selection.select_options = options.to_vec();
        self.set_returns_i32(at as i32);
        true
    }

    /// `Duel.MdOptions`.
    pub(crate) fn md_options(&mut self, all: Vec<(u64, bool)>) {
        self.core.first.all = all;
    }
}

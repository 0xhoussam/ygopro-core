//! Fork extension (md A40): the choice an activation opens with, asked before it.
//!
//! The original asks "Use which effect?" before a card is activated, with the options that cannot be used closed and a
//! way back. The scripts ask while the effect is being activated (its cost or target function). So when a player picks
//! an effect, its cost and target functions are run up to their first `Duel.SelectOption`, with only the script
//! functions that change nothing allowed (`read_only`); what they may write (the links of the chain, labels,
//! categories and properties) is put back. The options found are asked with `MSG_SELECT_FIRST`, and the activation's own
//! `Duel.SelectOption` then takes the answer, or asks with the closed options too ([`c::ASK_PLACED`]). A function that does anything else first keeps its question where it is.
//!
//! Fork extension (md A45): which effect of a card is activated, asked once the card is in its zone. The original places
//! a Spell or Trap face-up before it asks which of its effects to use. The scripts register such effects one by one, so
//! the player's answer names one of them before the card moves. With [`c::ASK_WHICH`] the answer names the card, and
//! the effect is asked for between the placement and the chain link.
//!
//! Fork extension (md A48): the options of the optional triggers on offer are told before their prompt.

use crate::api::Duel;
use crate::chain::Chain;
use crate::ids::{CardId, EffectId, GroupId};
use crate::processor::{Flow, Unit};
use crate::types::constants as c;
use crate::types::Player;

/// The choice asked first and its answer.
#[derive(Debug, Default)]
pub(crate) struct FirstChoice {
    /// A read-only run is looking for the choice of this player.
    looker: u8,
    /// Whether that run is on: no message is sent meanwhile.
    pub(crate) looking: bool,
    /// The flag effects the run did not register: their card (none for a player) and code.
    left_flags: Vec<(Option<CardId>, u32)>,
    /// The groups from this one on were made by the run.
    own_groups: u32,
    /// The options the run found.
    found: Option<Vec<(u64, bool)>>,
    /// `Duel.MdOptions`: every option of the next `Duel.SelectOption`.
    all: Vec<(u64, bool)>,
    /// The question on screen.
    asked: Option<Asked>,
    /// The option chosen for the effect being activated.
    answer: Option<(EffectId, u8, u64)>,
    /// The options kept for the question of the effect being activated ([`c::ASK_PLACED`]).
    kept: Option<(EffectId, u8, Vec<(u64, bool)>)>,
    /// `Duel.SelectOption` asks with the closed options too.
    all_asked: Option<Vec<(u64, bool)>>,
    /// The effects one of which the card being activated will use.
    which: Option<Which>,
}

/// The effects of a card that is activated with its effect still open.
#[derive(Debug)]
struct Which {
    player: u8,
    /// Whether a command of the player's own turn activates the card, not an answer in a chain window.
    command: bool,
    /// In the card's order: description, and the link if the effect can be used.
    options: Vec<(u64, Option<Chain>)>,
}

impl FirstChoice {
    /// The effect is activated: an answer it did not take is void.
    pub(crate) fn forget(&mut self) {
        self.answer = None;
        self.kept = None;
        self.which = None;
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

impl FirstChoice {
    /// A flag effect is about to be registered (md A49). In a read-only run it is left out: a cost such as "only once per
    /// Chain" registers one before the choice, and nothing up to the choice looks at it.
    pub(crate) fn leave_flag(&mut self, card: Option<CardId>, code: u32) -> bool {
        if self.looking {
            self.left_flags.push((card, code));
        }
        self.looking
    }

    /// How many flag effects with this code the read-only run left out on this card (md A88).
    pub(crate) fn left_on(&self, card: CardId, code: u32) -> usize {
        let it = (Some(card), code);
        self.left_flags
            .iter()
            .filter(|&&f| self.looking && f == it)
            .count()
    }

    /// `Card:ResetFlagEffect` in a read-only run: a function that marks a card while it works, as Zombie World's does,
    /// takes its own mark back (md A88).
    pub(crate) fn take_back(&mut self, card: CardId, code: u32) {
        self.left_flags.retain(|&f| f != (Some(card), code));
    }

    /// Whether a read-only run is on that did not make this group, so it may not change it (md A49).
    pub(crate) fn sees_group(&self, group: GroupId) -> bool {
        self.looking && group.0 < self.own_groups
    }

    /// Whether the read-only run left out a flag effect with this code, so its answer would be wrong.
    pub(crate) fn left_flag(&self, code: u32) -> bool {
        self.looking && self.left_flags.iter().any(|f| f.1 == code)
    }
}

impl Duel {
    /// Takes [`c::ASK_WHICH`] off the answer to a command or chain prompt, and says whether it was there.
    pub(crate) fn take_ask_which(&mut self) -> bool {
        self.core.first.which = None;
        let r = self.returns_i32();
        let which = r > 0 && r & c::ASK_WHICH != 0 && self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT);
        if which {
            self.set_returns_i32(r & !c::ASK_WHICH);
        }
        which
    }

    /// Option `chain` of the prompt is activated with its effect still open. Nothing is left open when its card has only
    /// one effect of that class.
    pub(crate) fn leave_open(&mut self, player: Player, chain: usize, command: bool) {
        let links = self.core.chains.select_chains.clone();
        let effect = |l: &Chain| Some(l.triggering_effect);
        let key = |d: &Self, l: &Chain| {
            let (class, ordinal, _) = d.prompt_effect(effect(l));
            (d.effect_get_handler(l.triggering_effect), class, ordinal)
        };
        let (handler, class, _) = key(self, &links[chain]);
        let mut options: Vec<(u8, u64, Option<Chain>)> = Vec::new();
        for link in &links {
            let (h, k, ordinal) = key(self, link);
            if (h, k) == (handler, class) && options.iter().all(|o| o.0 != ordinal) {
                let description = self.effects[link.triggering_effect.0 as usize].description;
                options.push((ordinal, description, Some(link.clone())));
            }
        }
        let offered: Vec<_> = links.iter().map(effect).collect();
        for (entry, ordinal, description) in self.closed_effects(&offered) {
            let (h, k, _) = key(self, &links[entry as usize]);
            if (h, k) == (handler, class) {
                options.push((ordinal, description, None));
            }
        }
        if options.len() < 2 {
            return;
        }
        options.sort_by_key(|o| o.0);
        self.core.first.which = Some(Which {
            player: player.id(),
            command,
            options: options.into_iter().map(|o| (o.1, o.2)).collect(),
        });
    }

    /// Whether the effect of the card being activated is still open.
    pub(crate) fn is_effect_open(&self) -> bool {
        self.core.first.which.is_some()
    }

    /// `Unit::SelectFirst`: which effect the card in its zone uses, or which option its effect takes.
    pub(crate) fn select_first(&mut self, player: Player, card: CardId, ask: bool) -> Flow {
        let first = &self.core.first;
        let options: Vec<(u64, bool)> = match (&first.all_asked, &first.which) {
            (Some(all), _) => all.clone(),
            (None, Some(which)) => which.options.iter().map(|o| (o.0, o.1.is_some())).collect(),
            (None, None) => return Flow::Done,
        };
        if ask {
            self.emit_select_first(player, card, true, &options);
            return Flow::Next;
        }
        let at = usize::try_from(self.returns_i32()).ok();
        let Some(at) = at.filter(|&i| options.get(i).is_some_and(|o| o.1)) else {
            emit!(self, |w| {
                w.u8(c::MSG_RETRY as u8);
            });
            return Flow::Next;
        };
        if self.core.first.all_asked.take().is_some() {
            // The script counts the options it gave.
            let given = options[..at].iter().filter(|o| o.1).count();
            self.set_returns_i32(given as i32);
        }
        Flow::Done
    }

    /// `Duel.SelectOption` of the effect whose question was kept for now: asks it with the closed options too.
    pub(crate) fn ask_kept(&mut self, player: u8, options: &[u64]) -> bool {
        let Some((effect, asked, all)) = &self.core.first.kept else {
            return false;
        };
        let open = all.iter().filter(|o| o.1).map(|o| o.0);
        if self.core.reason_effect != Some(*effect)
            || player != *asked
            || !open.eq(options.iter().copied())
        {
            return false;
        }
        let (Some(card), Some(player)) =
            (self.effect_get_handler(*effect), Player::from_id(player))
        else {
            return false;
        };
        self.core.first.all_asked = self.core.first.kept.take().map(|k| k.2);
        self.core.selection.select_options = options.to_vec();
        self.proc.emplace(Unit::SelectFirst { player, card });
        true
    }

    /// The effect is chosen: its link takes the place of the one the card was activated with.
    pub(crate) fn take_which(&mut self) {
        let at = usize::try_from(self.returns_i32()).unwrap_or(0);
        let Some(which) = self.core.first.which.take() else {
            return;
        };
        let Some((_, Some(chosen))) = which.options.into_iter().nth(at) else {
            return;
        };
        let e = chosen.triggering_effect;
        if which.command {
            let code = self.effects[e.0 as usize].code;
            let link = &mut self.core.chains.new_chains[0];
            link.triggering_effect = e;
            link.evt.event_code = code;
        } else if chosen.triggering_player > 1 {
            // A window of a phase completes the link it takes: player, event and state are those of the card (md A66).
            self.core.chains.new_chains[0].triggering_effect = e;
        } else {
            self.core
                .triggers
                .delayed_quick
                .retain(|(de, devt)| !(*de == e && *devt == chosen.evt));
            self.core.chains.new_chains[0] = chosen;
        }
        self.effect_dec_count(e, which.player);
    }

    fn emit_select_first(
        &mut self,
        player: Player,
        card: CardId,
        placed: bool,
        options: &[(u64, bool)],
    ) {
        let cards = &self.cards;
        emit!(self, |w| {
            let card = &cards[card.0 as usize];
            w.u8(c::MSG_SELECT_FIRST as u8)
                .u8(player.id())
                .u8(u8::from(placed));
            w.u32(card.data.code);
            card.write_info_location(w);
            w.u8(options.len() as u8);
            for &(description, open) in options {
                w.u64(description).u8(u8::from(open));
            }
        });
    }

    /// Fork extension (md A48): tells which of the optional effects on offer open with a choice, and its options. The
    /// original asks for the choice in place of a yes / no.
    pub(crate) fn tell_trigger_choices(&mut self, player: Player, chains: std::ops::Range<usize>) {
        if !self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            return;
        }
        let choices: Vec<(u32, Vec<(u64, bool)>)> = (0..)
            .zip(chains)
            .filter_map(|(entry, chain)| Some((entry, self.first_choice(player, chain)?)))
            .collect();
        if choices.is_empty() {
            return;
        }
        emit!(self, |w| {
            w.u8(c::MSG_TRIGGER_CHOICES as u8).u32(choices.len() as u32);
            for (entry, options) in &choices {
                w.u32(*entry).u8(options.len() as u8);
                for &(description, open) in options {
                    w.u64(description).u8(u8::from(open));
                }
            }
        });
    }

    /// The place of `effect` among the links on offer.
    pub(crate) fn link_on_offer(&self, effect: Option<EffectId>) -> Option<usize> {
        let links = &self.core.chains.select_chains;
        links
            .iter()
            .position(|l| Some(l.triggering_effect) == effect)
    }

    /// Asks the choice that option `chain` of the prompt opens with, if it has one. The prompt's answer is kept.
    pub(crate) fn ask_first(&mut self, player: Player, chain: usize) -> bool {
        self.core.first.answer = None;
        self.core.first.kept = None;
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
        self.emit_select_first(player, handler, false, &options);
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
        if r == c::ASK_PLACED {
            self.core.first.kept = Some((asked.effect, asked.player, asked.options));
        } else if r != c::ASK_LATER {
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
        self.core.first.left_flags.clear();
        self.core.first.own_groups = self.groups.next_id().0;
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
        if !first.looking {
            return false;
        }
        let all = std::mem::take(&mut first.all);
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

    /// A question with one answer is not asked: the original takes it (md A67). With closed options beside it
    /// (`Duel.MdOptions`) it is.
    pub(crate) fn take_only_answer(&mut self, options: &[u64]) -> bool {
        let all = std::mem::take(&mut self.core.first.all);
        let beside = all.iter().any(|o| !o.1)
            && (all.iter().filter(|o| o.1).map(|o| o.0)).eq(options.iter().copied());
        if options.len() != 1 || beside || !self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            return false;
        }
        self.core.selection.select_options = options.to_vec();
        self.set_returns_i32(0);
        true
    }

    /// `Duel.MdOptions`.
    pub(crate) fn md_options(&mut self, all: Vec<(u64, bool)>) {
        self.core.first.all = all;
    }
}

//! Fork extension (md A43): the value that an effect on a player shows in the list of attached effects.
//!
//! A script keeps a declared Type, card or number where its own functions find it. `Duel.MdShowRule` tells once per duel
//! where that is for a card, and the engine reads it when the card's effect is registered for a player; the value goes
//! with the effect as `Effect.MdShow` puts it.

use std::collections::HashMap;

use crate::api::Duel;
use crate::ids::{CardId, EffectId};
use crate::script::lua::ChainInfo;

/// `CHAININFO_TRIGGERING_EFFECT`, `CHAININFO_TARGET_PARAM`, `CHAININFO_CHAIN_ID`.
const TRIGGERING_EFFECT: i64 = 1;
const TARGET_PARAM: i64 = 10;
const CHAIN_ID: i64 = 13;
/// The kind that shows a Monster Type.
const RACE: u8 = 1;

/// Where a script keeps the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// The effect's label.
    Label,
    /// Its second label.
    SecondLabel,
    /// One less than its label.
    LabelLess,
    /// Its value.
    Value,
    /// The parameter of the chain link.
    Param,
    /// The label of the effect that resolves.
    LinkLabel,
    /// The card the link answers.
    Answered,
    /// The card `Duel.SelectMatchingCard` returned last.
    Picked,
}

#[derive(Debug, Clone)]
pub(crate) struct ShowRule {
    pub(crate) kind: u8,
    pub(crate) source: Source,
    /// What is shown for a value; empty: the value itself.
    pub(crate) words: Vec<(i64, u64)>,
}

#[derive(Debug, Default)]
pub(crate) struct Shown {
    rules: HashMap<u32, ShowRule>,
    /// The first card of the last `Duel.SelectMatchingCard`.
    pub(crate) picked: Option<CardId>,
    /// The link, the card and the value it shows: a resolution shows one, whichever effect is listed.
    said: Option<(i64, u32, u64)>,
}

impl Duel {
    pub(crate) fn md_show_rule(&mut self, code: u32, rule: ShowRule) {
        self.core.shown.rules.insert(code, rule);
    }

    /// `effect` is about to be registered for a player.
    pub(crate) fn show_by_rule(&mut self, effect: EffectId) {
        if self.core.shown.rules.is_empty() {
            return;
        }
        let owner = self.effects[effect.0 as usize].owner;
        let Some(code) = owner.map(|k| self.original_code(k)) else {
            return;
        };
        let Some(rule) = self.core.shown.rules.get(&code).cloned() else {
            return;
        };
        let link = match self.chain_info(0, CHAIN_ID) {
            ChainInfo::Int(id) if self.current_chain_count(false) > 0 => Some(id),
            _ => None,
        };
        let value = match self.core.shown.said {
            Some((l, k, v)) if Some(l) == link && k == code => v,
            _ => {
                let Some(raw) = self.shown_value(effect, &rule) else {
                    return;
                };
                let word = rule.words.iter().find(|w| w.0 == raw).map(|w| w.1);
                #[expect(clippy::cast_sign_loss, reason = "a code, a Type or a number")]
                let value = if rule.words.is_empty() {
                    Some(raw as u64)
                } else {
                    word
                };
                let Some(value) = value.filter(|&v| v != 0) else {
                    return;
                };
                self.core.shown.said = link.map(|l| (l, code, value));
                value
            }
        };
        self.effects[effect.0 as usize].shown = Some((rule.kind, value));
    }

    fn shown_value(&mut self, effect: EffectId, rule: &ShowRule) -> Option<i64> {
        let label = |d: &Self, e: EffectId, n: usize| -> Option<i64> {
            let labels = &d.effects[e.0 as usize].label;
            Some(labels.get(n).copied().unwrap_or(0)).filter(|_| n == 0 || labels.len() > n)
        };
        match rule.source {
            Source::Label => label(self, effect, 0),
            Source::SecondLabel => label(self, effect, 1),
            Source::LabelLess => label(self, effect, 0).map(|v| v - 1),
            Source::Value => Some(i64::from(self.effects[effect.0 as usize].value)),
            Source::Param => match self.chain_info(0, TARGET_PARAM) {
                ChainInfo::Int(v) => Some(v),
                _ => None,
            },
            Source::LinkLabel => match self.chain_info(0, TRIGGERING_EFFECT) {
                ChainInfo::Effect(Some(e)) => label(self, e, 0),
                _ => None,
            },
            Source::Answered => {
                let before = u8::try_from(self.current_chain_count(false) - 1).ok()?;
                if before == 0 {
                    return None;
                }
                let ChainInfo::Effect(Some(e)) = self.chain_info(before, TRIGGERING_EFFECT) else {
                    return None;
                };
                let card = self.effect_get_handler(e)?;
                Some(i64::from(self.card_original_code_rule(card).0))
            }
            Source::Picked => {
                let card = self.core.shown.picked?;
                Some(if rule.kind == RACE {
                    self.cards[card.0 as usize].data.race as i64
                } else {
                    i64::from(self.card_original_code_rule(card).0)
                })
            }
        }
    }
}

//! Fork extension (md A41): what the client tells the players of a script's questions and of what it changes.

use crate::api::Duel;
use crate::types::constants as c;

impl Duel {
    /// The original code (`Card.GetOriginalCode`) of the card whose effect is being carried out, 0 for none.
    pub(crate) fn asking_code(&self) -> u32 {
        self.core
            .reason_effect
            .and_then(|e| self.effect_get_handler(e))
            .map_or(0, |k| self.original_code(k))
    }

    /// `Card.GetOriginalCode`.
    pub(crate) fn original_code(&self, card: crate::ids::CardId) -> u32 {
        let d = &self.cards[card.0 as usize].data;
        if d.alias != 0 && d.code.abs_diff(d.alias) < 10 {
            d.alias
        } else {
            d.code
        }
    }

    /// `MSG_ASKER`, before a script's question.
    pub(crate) fn tell_asker(&mut self) {
        if self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            let code = self.asking_code();
            emit!(self, |w| {
                w.u8(c::MSG_ASKER as u8).u32(code);
            });
        }
    }

    /// `MSG_DECK_ORDERED`.
    pub(crate) fn tell_deck_ordered(&mut self, player: u8, code: u32) {
        if self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            emit!(self, |w| {
                w.u8(c::MSG_DECK_ORDERED as u8).u8(player).u32(code);
            });
        }
    }

    /// `MSG_DIE_CHANGED` for each die whose result differs in `new`.
    pub(crate) fn tell_dice_changed(&mut self, new: &[u8]) {
        let Some(e) = self.core.reason_effect else {
            return;
        };
        if !self.field.is_flag(c::DUEL_MD_CHAIN_EFFECT) {
            return;
        }
        let player = self.effect_handler_player(e);
        for (old, new) in self.dice_results().into_iter().zip(new.iter().copied()) {
            if old != 0 && old != new {
                emit!(self, |w| {
                    w.u8(c::MSG_DIE_CHANGED as u8).u8(player).u8(old).u8(new);
                });
            }
        }
    }
}

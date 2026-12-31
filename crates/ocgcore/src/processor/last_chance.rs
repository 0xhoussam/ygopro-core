//! Fork extension (md A33): what an answer to `MSG_SELECT_CHAIN` gives up.
//!
//! The md client's Auto setting asks a player to respond when an effect they can use is about to lose its last chance.
//! Only the engine can tell: the limit is in the effect's own condition ("during the Main Phase"), or in an effect of
//! the other player that forbids activations in the Battle Phase or while a monster attacks. This query runs those
//! conditions as they will be read in a later phase, and puts the duel back.

use super::Unit;
use crate::api::{Duel, LastChance};
use crate::card::CardId;
use crate::effects::CArg;
use crate::ids::EffectId;
use crate::types::constants as c;
use crate::types::Player;

impl Duel {
    /// See [`Duel::query_last_chance`].
    pub(crate) fn last_chance(&mut self, team: u8, phases: u32) -> Option<LastChance> {
        let player = Player::from_id(team)?;
        if self.error.is_some() {
            return None;
        }
        match self.proc.units.front().map(|f| &f.unit) {
            Some(Unit::SelectChain { player: p, .. }) if *p == player => {}
            _ => return None,
        }
        let (phase, attacker) = (self.infos.phase, self.core.battle.attacker);
        let options = self.core.chains.select_chains.clone();
        let now = self.activation_locks(player.id());

        let mut expires = Vec::with_capacity(options.len());
        for ch in &options {
            // the option's own player is set only once it is chosen
            let (e, p) = (ch.triggering_effect, player.id());
            let mut lost = phases != 0;
            for bit in (0..u32::BITS).map(|b| 1 << b).filter(|b| phases & b != 0) {
                self.infos.phase = bit;
                if self.effect_is_activateable(e, p, &ch.evt, [false, true, true, true, false]) {
                    lost = false;
                    break;
                }
            }
            self.infos.phase = phase;
            // a condition may note what it saw in its effect: the last run is the real one
            self.effect_is_activateable(e, p, &ch.evt, [false, true, true, true, false]);
            expires.push(lost);
        }

        self.infos.phase = c::PHASE_BATTLE_STEP as u32;
        let battle = self.activation_locks(player.id());
        let battle_lock = self.locks_more(player.id(), &options, &now, &battle, phase);

        let (mut attack_lock, mut announce) = (false, Vec::new());
        if self.infos.turn_player != player {
            let monsters: Vec<CardId> = self.field.players[usize::from(1 - player.id())]
                .mzone
                .iter()
                .flatten()
                .copied()
                .filter(|m| {
                    u64::from(self.cards[m.0 as usize].position) & c::POS_FACEUP_ATTACK != 0
                })
                .collect();
            for &m in &monsters {
                self.infos.phase = c::PHASE_BATTLE_STEP as u32;
                self.core.battle.attacker = None;
                let shielded = self.immunities(m);
                self.core.battle.attacker = Some(m);
                let locks = self.activation_locks(player.id());
                attack_lock = self.immunities(m) > shielded
                    || self.locks_more(player.id(), &options, &battle, &locks, phase);
                if attack_lock {
                    break;
                }
            }
            for m in monsters {
                self.core.battle.attacker = Some(m);
                self.announce_effects(m, 1 - player.id(), &mut announce);
            }
        }
        self.infos.phase = phase;
        self.core.battle.attacker = attacker;
        Some(LastChance {
            battle_lock,
            attack_lock,
            expires,
            announce,
        })
    }

    /// Adds the codes of the cards with a continuous effect that would apply when `m` of `controller` declares an
    /// attack, as [`Self::activation_locks`] with the attacker set.
    fn announce_effects(&mut self, m: CardId, controller: u8, codes: &mut Vec<u32>) {
        let code = c::EVENT_ATTACK_ANNOUNCE as u32;
        let mut effects = self.field.effects.continuous.range(code);
        effects.extend(self.cards[m.0 as usize].effects.single.range(code));
        effects.retain(|&e| {
            let d = &self.effects[e.0 as usize];
            // an Equip Card's effect is about its own monster
            let equipped = d
                .handler
                .and_then(|h| self.cards[h.0 as usize].equiping_target);
            u64::from(d.kind) & c::EFFECT_TYPE_CONTINUOUS != 0 && equipped.is_none_or(|t| t == m)
        });
        if effects.is_empty() {
            return;
        }
        let evt = crate::chain::TEvent {
            trigger_card: None,
            event_cards: Some(self.new_event_group(vec![m])),
            event_code: code,
            event_player: controller,
            reason_player: controller,
            ..self.core.triggers.nil_event.clone()
        };
        for e in effects {
            let by = self.effect_handler_player(e);
            let Some(owner) = self.effects[e.0 as usize].owner else {
                continue;
            };
            if by == controller && self.effect_is_activateable(e, by, &evt, [false; 5]) {
                let code = self.cards[owner.0 as usize].data.code;
                if !codes.contains(&code) {
                    codes.push(code);
                }
            }
        }
    }

    /// The `EFFECT_CANNOT_ACTIVATE` effects on `player` whose conditions hold as the duel stands.
    fn activation_locks(&mut self, player: u8) -> Vec<EffectId> {
        self.filter_player_effect(player, c::EFFECT_CANNOT_ACTIVATE)
    }

    /// The number of `EFFECT_IMMUNE_EFFECT` effects that hold on `card` as the duel stands.
    fn immunities(&mut self, card: CardId) -> usize {
        self.filter_effect(card, c::EFFECT_IMMUNE_EFFECT as u32)
            .len()
    }

    /// Whether the locks `after` forbid more than `before`: one more lock, or an option that a lock's value lets
    /// through in the current phase and not as the duel is set now (phase and attacker).
    fn locks_more(
        &mut self,
        player: u8,
        options: &[crate::chain::Chain],
        before: &[EffectId],
        after: &[EffectId],
        phase: u32,
    ) -> bool {
        if after.iter().any(|e| !before.contains(e)) {
            return true;
        }
        let later = self.infos.phase;
        for &lock in after {
            for ch in options {
                let args = [
                    CArg::Effect(Some(ch.triggering_effect)),
                    CArg::Int(i64::from(player)),
                ];
                if !self.effect_check_value_condition(lock, &args) {
                    continue;
                }
                self.infos.phase = phase;
                let was = std::mem::replace(&mut self.core.battle.attacker, None);
                let already = self.effect_check_value_condition(lock, &args);
                self.infos.phase = later;
                self.core.battle.attacker = was;
                if !already {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Frame, Unit};
    use crate::api::*;
    use crate::types::constants as c;
    use crate::types::{Location, Player, Position};
    use std::borrow::Cow;

    #[test]
    #[cfg_attr(
        miri,
        ignore = "creates a Lua state: Miri cannot execute the C Lua library"
    )]
    fn the_last_chance_query_reads_the_conditions_of_a_later_phase() {
        struct Data;
        impl Host for Data {
            fn card_data(&mut self, code: u32) -> Option<CardData> {
                Some(CardData {
                    code,
                    card_type: (c::TYPE_MONSTER | c::TYPE_EFFECT) as u32,
                    ..CardData::default()
                })
            }
            fn load_script(&mut self, _: &str) -> Option<Cow<'_, [u8]>> {
                Some(Cow::Borrowed(b"function c1.initial_effect() end"))
            }
        }
        let place = |team, position| NewCard {
            team,
            duelist: 0,
            controller: team,
            code: 1,
            location: Location::MZONE,
            sequence: 0,
            position,
        };
        let mut d = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .card(place(Player::One, Position::FACEUP_ATTACK))
            .card(place(Player::Two, Position::FACEUP_ATTACK))
            .build()
            .unwrap();
        for (i, name) in ["mine", "theirs"].into_iter().enumerate() {
            let h = d.cards[i].lua.clone();
            d.lua_mut().set_global_object(name, &h);
        }
        let consts: String = [
            ("PHASE_MAIN1", c::PHASE_MAIN1),
            ("PHASE_BATTLE_START", c::PHASE_BATTLE_START),
            ("PHASE_BATTLE_STEP", c::PHASE_BATTLE_STEP),
            ("PHASE_BATTLE", c::PHASE_BATTLE),
            ("EFFECT_TYPE_QUICK_O", c::EFFECT_TYPE_QUICK_O),
            ("EFFECT_TYPE_FIELD", c::EFFECT_TYPE_FIELD),
            ("EVENT_FREE_CHAIN", c::EVENT_FREE_CHAIN),
            ("EFFECT_CANNOT_ACTIVATE", c::EFFECT_CANNOT_ACTIVATE),
            ("EFFECT_FLAG_PLAYER_TARGET", 0x800),
            ("LOCATION_MZONE", c::LOCATION_MZONE),
            ("EFFECT_TYPE_SINGLE", c::EFFECT_TYPE_SINGLE),
            ("EFFECT_TYPE_CONTINUOUS", c::EFFECT_TYPE_CONTINUOUS),
            ("EVENT_ATTACK_ANNOUNCE", c::EVENT_ATTACK_ANNOUNCE),
        ]
        .iter()
        .map(|(n, v)| format!("{n} = {v}\n"))
        .collect();
        assert!(d.load_script("=const", consts.as_bytes()));
        let first = d.effects.len();
        assert!(d.load_script(
            "=quick",
            b"seen = {}
              for i, con in ipairs{
                  function(e) seen[#seen+1] = Duel.GetCurrentPhase() return Duel.GetCurrentPhase() == PHASE_MAIN1 end,
                  function() return Duel.GetCurrentPhase() >= PHASE_BATTLE_START and Duel.GetCurrentPhase() <= PHASE_BATTLE
                      or Duel.GetCurrentPhase() == PHASE_MAIN1 end,
                  function() return true end,
              } do
                  local e = Effect.CreateEffect(mine)
                  e:SetType(EFFECT_TYPE_QUICK_O) e:SetCode(EVENT_FREE_CHAIN) e:SetRange(LOCATION_MZONE)
                  e:SetCondition(con) mine:RegisterEffect(e)
              end"
        ));
        for i in first..d.effects.len() {
            let ch = crate::chain::Chain::new(crate::ids::EffectId(i as u32));
            d.core.chains.select_chains.push(ch);
        }
        d.infos.phase = c::PHASE_MAIN1 as u32;
        d.infos.turn_player = Player::Two;
        assert_eq!(d.query_last_chance(0, 8), None, "no prompt");
        d.proc.units.clear();
        d.proc.units.push_front(Frame {
            unit: Unit::SelectChain {
                player: Player::One,
                spe_count: 0,
                forced: false,
            },
            step: 0,
        });
        assert_eq!(d.query_last_chance(1, 8), None, "the other player's prompt");
        let ask = |d: &mut Duel, phases: u64| {
            let q = d.query_last_chance(0, phases as u32).unwrap();
            assert_eq!(d.infos.phase, c::PHASE_MAIN1 as u32);
            assert_eq!(d.core.battle.attacker, None);
            (q.battle_lock, q.attack_lock, q.expires)
        };
        let battle = c::PHASE_BATTLE_START | c::PHASE_BATTLE_STEP | c::PHASE_BATTLE;
        assert_eq!(
            ask(&mut d, battle),
            (false, false, vec![true, false, false])
        );
        assert_eq!(
            ask(&mut d, c::PHASE_END),
            (false, false, vec![true, true, false])
        );
        assert_eq!(ask(&mut d, 0), (false, false, vec![false; 3]));
        assert!(d.load_script(
            "=last",
            b"assert(seen[#seen] == PHASE_MAIN1, 'the last run is the real one')"
        ));
        // "While this card attacks, your opponent cannot activate cards or effects."
        assert!(d.load_script(
            "=attack",
            b"local e = Effect.CreateEffect(theirs)
              e:SetType(EFFECT_TYPE_FIELD) e:SetProperty(EFFECT_FLAG_PLAYER_TARGET) e:SetCode(EFFECT_CANNOT_ACTIVATE)
              e:SetRange(LOCATION_MZONE) e:SetTargetRange(0, 1) e:SetValue(1)
              e:SetCondition(function(e) return Duel.GetAttacker() == e:GetHandler() end)
              theirs:RegisterEffect(e)"
        ));
        assert_eq!(ask(&mut d, battle), (false, true, vec![true, false, false]));
        // "When this card declares an attack": only the card is named.
        assert_eq!(d.query_last_chance(0, 8).unwrap().announce, []);
        assert!(d.load_script(
            "=announce",
            b"local e = Effect.CreateEffect(theirs)
              e:SetType(EFFECT_TYPE_SINGLE + EFFECT_TYPE_CONTINUOUS) e:SetCode(EVENT_ATTACK_ANNOUNCE)
              e:SetCondition(function(e, tp, eg) return eg:GetFirst() == e:GetHandler() and
                  Duel.GetAttacker() == e:GetHandler() end)
              e:SetOperation(function() error('the operation is not run') end)
              theirs:RegisterEffect(e)"
        ));
        assert_eq!(d.query_last_chance(0, 8).unwrap().announce, [1]);
        d.infos.turn_player = Player::One;
        assert!(!ask(&mut d, battle).1, "the asked player's own turn");
        // "Your opponent cannot activate cards or effects during the Battle Phase", in the lock's value
        assert!(d.load_script(
            "=battle",
            b"local e = Effect.CreateEffect(theirs)
              e:SetType(EFFECT_TYPE_FIELD) e:SetProperty(EFFECT_FLAG_PLAYER_TARGET) e:SetCode(EFFECT_CANNOT_ACTIVATE)
              e:SetTargetRange(1, 0) e:SetValue(function() return Duel.GetCurrentPhase() == PHASE_BATTLE_STEP end)
              Duel.RegisterEffect(e, 0)"
        ));
        assert!(ask(&mut d, battle).0);
    }
}

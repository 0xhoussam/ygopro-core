//! Effect shapes and card moves only a few cards use: Skill cards, "Command Duel" spells, Madolche Chateau, Soul Crossing...

use crate::api::{CardData, Duel, Host, NewCard};
use crate::field;
use crate::types::constants as c;
use crate::types::{Location, Player, Position};
use std::borrow::Cow;

const FUSION: u32 = 7_000_001;
/// Begins face-down in the tests of `original_run`.
const HIDDEN: u32 = 7_000_003;
/// Not affected by other cards, by its own text (the script is the test's).
const IMMUNE: u32 = 7_000_002;
const SPELL_TOKEN: u32 = 50;
const SPELL: u32 = 51;
const TRAP: u32 = 52;
const LASTING_TRAP: u32 = 53;
const TOKEN: u32 = 54;

/// Every card is a Level 4 Normal Monster, except [`SPELL_TOKEN`], [`SPELL`], [`TRAP`], [`LASTING_TRAP`] and [`TOKEN`].
struct Data;
impl Host for Data {
    fn card_data(&mut self, code: u32) -> Option<CardData> {
        let card_type = if code == SPELL_TOKEN {
            c::TYPE_SPELL | c::TYPE_TOKEN
        } else if code == SPELL {
            c::TYPE_SPELL
        } else if code == TRAP {
            c::TYPE_TRAP
        } else if code == LASTING_TRAP {
            c::TYPE_TRAP | c::TYPE_CONTINUOUS
        } else if code == TOKEN {
            c::TYPE_MONSTER | c::TYPE_NORMAL | c::TYPE_TOKEN
        } else if code == FUSION {
            c::TYPE_MONSTER | c::TYPE_FUSION
        } else {
            c::TYPE_MONSTER | c::TYPE_NORMAL
        };
        Some(CardData {
            code,
            card_type: card_type as u32,
            level: 4,
            ..CardData::default()
        })
    }
    fn load_script(&mut self, _: &str) -> Option<Cow<'_, [u8]>> {
        None
    }
}

/// Player 1 has the card `c0` (code `code`) at `location`, a card `c1` in the Monster Zone 3 and a Deck. `script` runs before the duel; its
/// function `startup` runs at the start of it. The idle prompts get `idle` in turn, the position prompts `position`, and a chain is passed.
fn play(
    code: u32,
    location: Location,
    pos: Position,
    script: &str,
    idle: &[i32],
    position: i32,
) -> Duel {
    play_with(0, code, location, pos, script, idle, position)
}

fn play_with(
    flags: u64,
    code: u32,
    location: Location,
    pos: Position,
    script: &str,
    idle: &[i32],
    position: i32,
) -> Duel {
    let card = |code, location, sequence, position| NewCard {
        team: Player::One,
        duelist: 0,
        controller: Player::One,
        code,
        location,
        sequence,
        position,
    };
    let mut d = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(flags)
        .card(card(code, location, 0, pos))
        .card(card(2, Location::MZONE, 3, Position::FACEUP_ATTACK))
        .card(card(3, Location::DECK, 0, Position::FACEDOWN_DEFENSE))
        .card(card(4, Location::DECK, 0, Position::FACEDOWN_DEFENSE))
        .build()
        .unwrap();
    for (i, name) in ["c0", "c1"].into_iter().enumerate() {
        let h = d.cards[i].lua.clone();
        d.lua_mut().set_global_object(name, &h);
    }
    let src = format!(
        "ran = 0
         function count() ran = ran + 1 end
         function effect(kind, code, operation)
             local e = Effect.CreateEffect(c0); e:SetType(kind); e:SetCode(code)
             if operation then e:SetOperation(operation) end
             return e
         end
         {script}
         local e = Effect.GlobalEffect(); e:SetType({kind}); e:SetCode({code})
         e:SetOperation(function() if startup then startup() end end)
         Duel.RegisterEffect(e, 0)",
        kind = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        code = c::EVENT_STARTUP,
    );
    assert!(d.load_script("=t", src.as_bytes()), "{:?}", d.error());
    d.start();
    let mut idle = idle.iter();
    for _ in 0..300 {
        let status = d.process();
        let messages = d.take_messages();
        match status {
            crate::Status::Continue => {}
            crate::Status::Awaiting => {
                let frames = crate::wire::frames(&messages).unwrap();
                let frame = frames.last().unwrap();
                let prompt = frame[0];
                let answer = match u64::from(prompt) {
                    c::MSG_SELECT_IDLECMD => match idle.next() {
                        Some(&answer) => answer,
                        None => break,
                    },
                    c::MSG_SELECT_POSITION => position,
                    // a mandatory effect is taken
                    c::MSG_SELECT_CHAIN => i32::from(frame[3] != 0) - 1,
                    // player 1, sequence 0 of the Spell & Trap Zones, or of the Monster Zones if those are offered
                    c::MSG_SELECT_PLACE => {
                        let zone = if frame[3] & 1 == 0 {
                            field::MZONE
                        } else {
                            field::SZONE
                        };
                        i32::from_le_bytes([0, zone, 0, 0])
                    }
                    other => panic!("unexpected prompt {other}"),
                };
                d.respond(&answer.to_le_bytes());
            }
            _ => break,
        }
    }
    assert_eq!(d.error(), None);
    d
}

/// A Spell that was activated goes where a redirection says, as any other card (md A70).
#[test]
fn an_activated_spell_is_returned_to_the_hand_instead() {
    let script = format!(
        "local e = effect({activate}, {free}, function(e)
             local r = Effect.CreateEffect(c0)
             r:SetType({single}); r:SetCode({redirect}); r:SetValue({hand})
             c0:RegisterEffect(r, true)
         end)
         c0:RegisterEffect(e)",
        activate = c::EFFECT_TYPE_ACTIVATE,
        free = c::EVENT_FREE_CHAIN,
        single = c::EFFECT_TYPE_SINGLE,
        redirect = c::EFFECT_TO_GRAVE_REDIRECT,
        hand = c::LOCATION_HAND,
    );
    let d = play(
        SPELL,
        Location::HAND,
        Position::FACEDOWN_DEFENSE,
        &script,
        &[5],
        0,
    );
    assert_eq!(d.cards[0].location, Location::HAND.bits() as u8);
}

/// "You can only control 1 ...": with one face-up, another cannot be activated.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_second_copy_of_a_unique_card_cannot_be_activated() {
    for (unique, want) in [("", 1), ("c1:SetUniqueOnField(1, 0, aux_any, 0xc)", 0)] {
        let script = format!(
            "function aux_any() return true end
             {unique}
             a = effect({}, {})
             c0:RegisterEffect(a)
             local e = Effect.GlobalEffect(); e:SetType({}); e:SetCode({})
             e:SetOperation(function() if a:IsActivatable(0) then count() end end)
             Duel.RegisterEffect(e, 0)",
            c::EFFECT_TYPE_ACTIVATE,
            c::EVENT_FREE_CHAIN,
            c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            c::EVENT_PHASE_START | c::PHASE_MAIN1,
        );
        let down = Position::FACEDOWN_DEFENSE;
        let mut d = play(SPELL, Location::HAND, down, &script, &[], 0);
        assert_eq!(ran(&mut d), want);
    }
}

fn at_startup(location: Location, script: &str) -> Duel {
    play(1, location, Position::FACEUP_ATTACK, script, &[], 0)
}

fn ran(d: &mut Duel) -> i64 {
    d.script_global_integer("ran").unwrap()
}

/// The answer to a `MSG_SELECT_CARD` / `MSG_SELECT_TRIBUTE` prompt: pick the first `min`
/// candidates (type 2: one byte per index), or cancel when the prompt allows it and wants none.
fn first_cards(frame: &[u8]) -> Vec<u8> {
    let min = u32::from_le_bytes([frame[3], frame[4], frame[5], frame[6]]);
    if min == 0 && frame[2] != 0 {
        return (-1i32).to_le_bytes().to_vec();
    }
    let want = min.max(1);
    let mut v = 2i32.to_le_bytes().to_vec();
    v.extend_from_slice(&want.to_le_bytes());
    v.extend((0..want).map(|i| u8::try_from(i).expect("a hand fits a byte")));
    v
}

const FIELD: u64 = c::EFFECT_TYPE_FIELD;
const SINGLE: u64 = c::EFFECT_TYPE_SINGLE;
const CONTINUOUS: u64 = c::EFFECT_TYPE_CONTINUOUS;

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_sent_to_the_deck_at_minus_two_leaves_the_game() {
    for location in [Location::DECK, Location::HAND, Location::MZONE] {
        let d = at_startup(
            location,
            &format!(
                "function startup() ran = Duel.SendtoDeck(c0, 0, -2, {}) end",
                c::REASON_RULE
            ),
        );
        let mut d = d;
        assert_eq!(ran(&mut d), 1, "one card was sent from {location:?}");
        assert_eq!(d.cards[0].location, 0, "from {location:?}");
        let p = &d.field.players[0];
        let id = crate::ids::CardId(0);
        assert!(!p.main.contains(&id) && !p.hand.contains(&id));
        assert_eq!(p.mzone[0], None);
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_that_left_the_game_can_come_back() {
    let d = at_startup(
        Location::MZONE,
        &format!(
            "function startup()
                 Duel.SendtoDeck(c0, 0, -2, {rule})
                 Duel.SendtoHand(c0, 0, {rule})
             end",
            rule = c::REASON_RULE
        ),
    );
    assert_eq!(d.cards[0].location, field::HAND);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_in_the_deck_hears_the_start_of_the_duel_and_a_destruction() {
    // Skill cards, Dark Paladin - Wave-Motion
    for code in [c::EVENT_STARTUP, c::EVENT_DESTROYED] {
        let mut d = at_startup(
            Location::DECK,
            &format!(
                "local e = effect({}, {code}, count); e:SetRange(0x5f); c0:RegisterEffect(e)
                 function startup() Duel.Destroy(c1, {}) end",
                FIELD | CONTINUOUS,
                c::REASON_EFFECT
            ),
        );
        assert_eq!(ran(&mut d), 1, "event {code}");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_single_effect_does_not_hear_an_event_raised_for_a_group_only() {
    // Soul Crossing, Turbo-Tainted Hot Rod GT19, Speedroid Maliciousmagnet: upstream raises these with `raise_event` alone
    for code in [c::EVENT_MSET, c::EVENT_SPSUMMON_NEGATED] {
        let mut d = at_startup(
            Location::MZONE,
            &format!(
                "c0:RegisterEffect(effect({}, {code}, count))
                 function startup() Duel.RaiseEvent(c0, {code}, nil, 0, 0, 0, 0) end",
                SINGLE | CONTINUOUS
            ),
        );
        assert_eq!(ran(&mut d), 0, "event {code}");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_single_effect_registered_for_a_player_hears_the_group_event() {
    // Basiltrice, Familiar of the Evil Eye: `Duel.RegisterEffect` files it with the field effects
    let mut d = at_startup(
        Location::MZONE,
        &format!(
            "Duel.RegisterEffect(effect({}, {code}, count), 0)
             function startup() Duel.RaiseEvent(c1, {code}, nil, 0, 0, 0, 0) end",
            SINGLE | CONTINUOUS,
            code = c::EVENT_SPSUMMON
        ),
    );
    assert_eq!(ran(&mut d), 1);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_can_go_to_the_hand_instead_of_the_deck() {
    // Madolche Chateau
    let d = at_startup(
        Location::GRAVE,
        &format!(
            "local e = effect({SINGLE}, {}); e:SetValue({}); c0:RegisterEffect(e)
             function startup() Duel.SendtoDeck(c0, nil, 0, {}) end",
            c::EFFECT_TO_DECK_REDIRECT,
            c::LOCATION_HAND,
            c::REASON_EFFECT
        ),
    );
    assert_eq!(d.cards[0].location, field::HAND);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_can_forbid_its_own_turn_set() {
    // Ghostrick Master Alucard
    let d = at_startup(
        Location::MZONE,
        &format!(
            "local e = effect({SINGLE}, {}); e:SetProperty({}); e:SetRange(4); c0:RegisterEffect(e)
             function startup() Duel.ChangePosition(Group.FromCards(c0, c1), {}) end",
            c::EFFECT_CANNOT_TURN_SET,
            0x0002_0000, // EFFECT_FLAG_SINGLE_RANGE
            c::POS_FACEDOWN_DEFENSE
        ),
    );
    assert_eq!(u64::from(d.cards[0].position), c::POS_FACEUP_ATTACK);
    assert_eq!(u64::from(d.cards[1].position), c::POS_FACEDOWN_DEFENSE);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_spell_that_is_a_token_is_activated_then_leaves_the_game() {
    // Command Duel 11, 12, 13 and JP2
    let script = format!(
        "c0:RegisterEffect(effect({}, {}, count))",
        c::EFFECT_TYPE_ACTIVATE,
        c::EVENT_FREE_CHAIN
    );
    let hand = Location::HAND;
    let down = Position::FACEDOWN_DEFENSE;
    let mut d = play(SPELL_TOKEN, hand, down, &script, &[5], 0);
    assert_eq!(ran(&mut d), 1);
    assert_eq!(d.cards[0].location, 0);
    assert_eq!(d.field.players[0].szone, [None; 8]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_face_down_attack_monster_is_flipped_or_turned_to_defense() {
    for to in [c::POS_FACEUP_ATTACK, c::POS_FACEDOWN_DEFENSE] {
        let d = play(
            1,
            Location::MZONE,
            Position::FACEDOWN_ATTACK,
            "",
            &[2],
            to as i32,
        );
        assert_eq!(u64::from(d.cards[0].position), to);
        let changed = c::STATUS_FORM_CHANGED as u32;
        assert_ne!(d.cards[0].status & changed, 0, "once per turn");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn debug_add_card_attaches_to_an_occupied_zone_and_knows_the_named_zones() {
    let add = |location, sequence| format!("Debug.AddCard(9, 0, 0, {location}, {sequence}, 1)\n");
    let script = [
        add(c::LOCATION_MZONE, 3), // under `c1`
        add(c::LOCATION_MMZONE, 1),
        add(c::LOCATION_EMZONE, 1),
        add(c::LOCATION_STZONE, 2),
        add(c::LOCATION_FZONE, 0),
        // upstream attaches only to the plain zones
        format!(
            "ran = Debug.AddCard(9, 0, 0, {}, 0, 1) == nil and 1 or 0",
            c::LOCATION_FZONE
        ),
    ]
    .concat();
    let mut d = at_startup(Location::GRAVE, &script);
    let id = |n| crate::ids::CardId(n);
    let p = &d.field.players[0];
    assert_eq!((p.mzone[1], p.mzone[6]), (Some(id(5)), Some(id(6))));
    assert_eq!((p.szone[2], p.szone[5]), (Some(id(7)), Some(id(8))));
    assert_eq!(d.cards[1].xyz_materials, [id(4)]);
    assert_eq!(d.cards[4].overlay_target, Some(id(1)));
    assert_eq!(ran(&mut d), 1);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_player_can_have_an_ignition_effect() {
    // Victory of the Shadow Riders
    let script = format!(
        "Duel.RegisterEffect(effect({}, 0, count), 0)",
        c::EFFECT_TYPE_IGNITION
    );
    let up = Position::FACEUP_ATTACK;
    let mut d = play(1, Location::MZONE, up, &script, &[5], 0);
    assert_eq!(ran(&mut d), 1);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_skill_card_can_use_its_id_as_a_marker() {
    let id = 300_205_004;
    let mut d = at_startup(
        Location::MZONE,
        &format!(
            "c0:RegisterEffect(effect({SINGLE}, {id}))
             local e = effect({FIELD}, {id} + 1); e:SetRange(4); e:SetTargetRange(4, 0); c0:RegisterEffect(e)
             -- a player hint: no type
             e = effect(0, {id} + 2); e:SetProperty({hint}); e:SetTargetRange(1, 0); Duel.RegisterEffect(e, 0)
             function startup()
                 if c0:IsHasEffect({id}) then ran = ran + 1 end
                 if c1:IsHasEffect({id} + 1) then ran = ran + 2 end
                 if Duel.IsPlayerAffectedByEffect(0, {id} + 2) then ran = ran + 4 end
             end",
            hint = 0x0400_0800, // EFFECT_FLAG_PLAYER_TARGET | EFFECT_FLAG_CLIENT_HINT
        ),
    );
    assert_eq!(ran(&mut d), 7);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_restriction_registered_as_a_continuous_effect_restricts_nothing() {
    // Archfiend's Conscription
    let mut d = at_startup(
        Location::HAND,
        &format!(
            "local e = effect({}, {}); e:SetProperty(0x800); e:SetTargetRange(1, 0); Duel.RegisterEffect(e, 0)
             function startup() ran = Duel.IsPlayerCanSpecialSummon(0) and 1 or 0 end",
            FIELD | CONTINUOUS,
            c::EFFECT_CANNOT_SPECIAL_SUMMON
        ),
    );
    assert_eq!(ran(&mut d), 1);
}

/// A battle with `DUEL_SINGLE_CHAIN_IN_DAMAGE_SUBSTEP` on or off: player 1's monster attacks
/// player 2's, which hears `EVENT_BATTLE_START` in the first damage substep and resolves a chain
/// there. The attacked monster carries a quick effect on `EVENT_FREE_CHAIN`, so the free-chain
/// windows around the chain have a candidate to offer: with the flag off the window behind the
/// resolved chain offers it, with the flag on (the Goat Format ruling) it does not — the window
/// is still shown, but empty. The flag must not stop the battle, and the trigger must fire the
/// same way under both. Both players hold decks of different sizes, so after the battle the duel
/// runs on until player 1 decks out and the duel ends for real (`MSG_WIN`), not by the iteration
/// cap.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_single_chain_damage_step_flag_closes_the_window_behind_a_damage_substep_chain() {
    // What one duel run showed the host, in order.
    #[derive(Debug)]
    enum Ev {
        Attack,
        DamageStepStart,
        DamageStepEnd,
        ChainEnd,
        /// A `MSG_SELECT_CHAIN` window: the player it was shown to and its option count.
        Window {
            player: u8,
            count: u32,
        },
        /// Any other message: it closes the group of windows behind a chain end.
        Other,
    }
    // Per flag: the free-chain windows inside the damage substep before the chain, and the ones
    // directly behind the chain end (up to the next message).
    let mut before = [Vec::new(), Vec::new()];
    let mut behind = [Vec::new(), Vec::new()];
    let mut rans = [0i64; 2];
    for (i, flag) in [0u64, c::DUEL_SINGLE_CHAIN_IN_DAMAGE_SUBSTEP]
        .into_iter()
        .enumerate()
    {
        let card = |team, controller, code, location, sequence| NewCard {
            team,
            duelist: 0,
            controller,
            code,
            location,
            sequence,
            position: Position::FACEUP_ATTACK,
        };
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            // attack on the first turn so the battle phase is reachable
            .flags(flag | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(Player::One, Player::One, 1, Location::MZONE, 0))
            .card(card(Player::Two, Player::Two, 2, Location::MZONE, 0));
        // decks of different sizes: player 1 decks out first, ending the duel for real
        for s in 0..7 {
            b = b.card(card(Player::One, Player::One, 3, Location::DECK, s));
        }
        for s in 0..8 {
            b = b.card(card(Player::Two, Player::Two, 4, Location::DECK, s));
        }
        let mut d = b.build().unwrap();
        let h = d.cards[1].lua.clone();
        d.lua_mut().set_global_object("c1", &h);
        // `c1` hears `EVENT_BATTLE_START` in the damage substep and activates there; the quick
        // effect on the same card is a free-chain candidate for the windows around the chain.
        // `EFFECT_FLAG_DAMAGE_STEP` (0x4000) lets it through the phase check during `PHASE_DAMAGE`.
        let script = format!(
            "ran = 0
             local e = Effect.CreateEffect(c1); e:SetType({t}); e:SetCode({ev})
             e:SetOperation(function() ran = ran + 1 end)
             c1:RegisterEffect(e)
             local q = Effect.CreateEffect(c1); q:SetType({qt}); q:SetCode({qv})
             q:SetProperty({qp})
             q:SetRange({r})
             q:SetOperation(function() end)
             c1:RegisterEffect(q)",
            t = c::EFFECT_TYPE_TRIGGER_O | c::EFFECT_TYPE_SINGLE,
            ev = c::EVENT_BATTLE_START,
            qt = c::EFFECT_TYPE_QUICK_O | c::EFFECT_TYPE_ACTIONS,
            qv = c::EVENT_FREE_CHAIN,
            qp = 0x4000,
            r = c::LOCATION_MZONE,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        let mut attacked = false;
        let mut went_to_bp = false;
        let mut ended = false;
        let mut log: Vec<Ev> = Vec::new();
        for _ in 0..500 {
            let status = d.process();
            let messages = d.take_messages();
            let frames = crate::wire::frames(&messages).unwrap();
            for f in frames.iter() {
                let code = u64::from(f[0]);
                match code {
                    c::MSG_ATTACK => log.push(Ev::Attack),
                    c::MSG_DAMAGE_STEP_START => log.push(Ev::DamageStepStart),
                    c::MSG_DAMAGE_STEP_END => log.push(Ev::DamageStepEnd),
                    c::MSG_CHAIN_END => log.push(Ev::ChainEnd),
                    c::MSG_SELECT_CHAIN => log.push(Ev::Window {
                        player: f[1],
                        count: u32::from_le_bytes([f[12], f[13], f[14], f[15]]),
                    }),
                    // the duel is over for the host once the winner is announced
                    c::MSG_WIN => ended = true,
                    _ => log.push(Ev::Other),
                }
            }
            match status {
                crate::Status::Continue => {}
                crate::Status::Awaiting => {
                    let frame = frames.last().unwrap();
                    let answer: Vec<u8> = match u64::from(frame[0]) {
                        c::MSG_SELECT_IDLECMD => {
                            let cmd: i32 = if went_to_bp {
                                7 // to the End Phase
                            } else {
                                went_to_bp = true;
                                6 // to the Battle Phase
                            };
                            cmd.to_le_bytes().to_vec()
                        }
                        c::MSG_SELECT_BATTLECMD if !attacked => {
                            attacked = true;
                            // command 1 (attack), attacker index 0
                            1i32.to_le_bytes().to_vec()
                        }
                        c::MSG_SELECT_BATTLECMD => 3i32.to_le_bytes().to_vec(), // to the End Phase
                        c::MSG_SELECT_CHAIN => (-1i32).to_le_bytes().to_vec(),
                        c::MSG_SELECT_EFFECTYN | c::MSG_SELECT_YESNO => {
                            1i32.to_le_bytes().to_vec() // yes
                        }
                        c::MSG_SELECT_CARD | c::MSG_SELECT_TRIBUTE => first_cards(frame),
                        other => panic!("flag {flag:#x}: unexpected prompt {other}"),
                    };
                    d.respond(&answer);
                }
                crate::Status::End => {
                    ended = true;
                    break;
                }
            }
            if ended {
                break;
            }
        }
        assert!(attacked, "flag {flag:#x}: the battle never started");
        assert!(
            ended,
            "flag {flag:#x}: the duel did not end within 500 iterations"
        );
        assert_eq!(d.error(), None, "flag {flag:#x}");
        rans[i] = ran(&mut d);
        // the chain resolved inside the damage substep: attack, damage step start, chain end,
        // damage step end, in that order
        let a = log.iter().position(|e| matches!(e, Ev::Attack));
        let s = log.iter().position(|e| matches!(e, Ev::DamageStepStart));
        let e = log.iter().position(|e| matches!(e, Ev::DamageStepEnd));
        let x = log.iter().position(|e| matches!(e, Ev::ChainEnd));
        assert!(
            a.is_some() && s.is_some() && e.is_some() && x.is_some(),
            "flag {flag:#x}: the battle did not run to the damage substep: {log:?}"
        );
        assert!(
            a < s && s < x && x < e,
            "flag {flag:#x}: the chain did not resolve inside the damage substep: {log:?}"
        );
        // split the windows at the first chain end: the free-chain windows inside the damage
        // substep before it, and the ones directly behind it (up to the next message)
        let mut in_substep = false;
        let mut seen_end = false;
        for ev in &log {
            match ev {
                Ev::DamageStepStart => in_substep = true,
                Ev::ChainEnd => seen_end = true,
                Ev::Window { player, count } => {
                    if seen_end {
                        behind[i].push((*player, *count));
                    } else if in_substep {
                        before[i].push((*player, *count));
                    }
                }
                Ev::Attack | Ev::DamageStepEnd | Ev::Other => {
                    if seen_end {
                        // a message after the chain end that is not a window closes the group
                        break;
                    }
                }
            }
        }
    }
    // the quick effect is a working candidate: it is offered before the chain under both flags
    for flag in [0u64, c::DUEL_SINGLE_CHAIN_IN_DAMAGE_SUBSTEP] {
        let i = usize::from(flag != 0);
        assert!(
            before[i].iter().any(|&(_, count)| count > 0),
            "flag {flag:#x}: the quick effect was never offered before the chain"
        );
    }
    // the follow-up window behind the resolved chain differs by flag: with the flag off the
    // quick effect is offered again; with the flag on the window stays empty
    let (off, on) = (&behind[0], &behind[1]);
    assert!(
        off.iter().any(|&(_, count)| count > 0),
        "flag 0x0: the window behind the damage substep chain offered nothing: {off:?}"
    );
    assert!(
        on.iter().all(|&(_, count)| count == 0),
        "flag set: the window behind the damage substep chain still offered something: {on:?}"
    );
    assert!(
        !off.is_empty() && !on.is_empty(),
        "the follow-up windows are missing"
    );
    // the trigger fires and resolves the same way under both flags
    assert_eq!(rans[0], 1, "flag 0x0: the trigger did not fire");
    assert_eq!(rans[1], 1, "flag set: the trigger did not fire");
}

/// An ignition effect offered as a free-chain candidate by the obsolete-ignition ruling:
/// `DUEL_TCG_FAST_EFFECT_IGNITION` offers it after any point event with an empty chain,
/// `DUEL_OCG_OBSOLETE_IGNITION` after a summon the turn player caused (and after every chain
/// end). The effect used to be refused up front; it must now be activatable from that window.
/// Both players hold decks of different sizes, so after the summon the duel runs on until
/// player 1 decks out and the duel ends for real (`MSG_WIN`), not by the iteration cap.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_ignition_effect_is_a_free_chain_candidate_under_its_flags() {
    struct Logging(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl Host for Logging {
        fn card_data(&mut self, code: u32) -> Option<CardData> {
            Data.card_data(code)
        }
        fn load_script(&mut self, _: &str) -> Option<std::borrow::Cow<'_, [u8]>> {
            None
        }
        fn log(&mut self, kind: crate::api::LogKind, m: &str) {
            self.0.borrow_mut().push(format!("{kind:?}: {m}"));
        }
    }
    for flag in [
        c::DUEL_OCG_OBSOLETE_IGNITION,
        c::DUEL_TCG_FAST_EFFECT_IGNITION,
    ] {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let card = |team, controller, code, location, sequence| NewCard {
            team,
            duelist: 0,
            controller,
            code,
            location,
            sequence,
            position: Position::FACEUP_ATTACK,
        };
        let mut b = Duel::builder(Logging(log.clone()))
            .seed([1, 2, 3, 4])
            .flags(flag)
            // the monster starts in the hand so the OCG ruling has a summon to react to
            .card(card(Player::One, Player::One, 1, Location::HAND, 0))
            .card(card(Player::Two, Player::Two, 2, Location::MZONE, 0));
        // decks of different sizes: player 1 decks out first, ending the duel for real
        for s in 0..7 {
            b = b.card(card(Player::One, Player::One, 3, Location::DECK, s));
        }
        for s in 0..8 {
            b = b.card(card(Player::Two, Player::Two, 4, Location::DECK, s));
        }
        let mut d = b.build().unwrap();
        let h = d.cards[0].lua.clone();
        d.lua_mut().set_global_object("c0", &h);
        let script = format!(
            "ran = 0
             local e = Effect.CreateEffect(c0); e:SetType({t}); e:SetCode({ev})
             e:SetRange({r})
             e:SetOperation(function() ran = ran + 1 end)
             c0:RegisterEffect(e)",
            t = c::EFFECT_TYPE_IGNITION | c::EFFECT_TYPE_ACTIONS,
            ev = c::EVENT_BATTLE_START,
            r = c::LOCATION_MZONE
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        let mut summoned = false;
        let mut activated = false;
        let mut ended = false;
        for _ in 0..500 {
            let status = d.process();
            let messages = d.take_messages();
            let frames = crate::wire::frames(&messages).unwrap();
            for f in frames.iter() {
                // the duel is over for the host once the winner is announced
                if u64::from(f[0]) == c::MSG_WIN {
                    ended = true;
                }
            }
            match status {
                crate::Status::Continue => {}
                crate::Status::Awaiting => {
                    let frame = frames.last().unwrap();
                    let answer: Vec<u8> = match u64::from(frame[0]) {
                        c::MSG_SELECT_IDLECMD => {
                            let cmd: i32 = if summoned {
                                7 // to the End Phase
                            } else {
                                summoned = true;
                                0 // summon the first monster
                            };
                            cmd.to_le_bytes().to_vec()
                        }
                        c::MSG_SELECT_CHAIN => {
                            // byte 12 is the option count: activate the first effect that is
                            // offered, then pass. The ruling re-offers the effect after every
                            // chain end, so activating each re-offered chain would loop forever
                            // and the duel would never reach its end.
                            let count =
                                u32::from_le_bytes([frame[12], frame[13], frame[14], frame[15]]);
                            if count > 0 && !activated {
                                activated = true;
                                0i32
                            } else {
                                -1i32
                            }
                            .to_le_bytes()
                            .to_vec()
                        }
                        c::MSG_SELECT_PLACE => {
                            // [who, location, sequence]: the first player, Monster Zone, sequence 0
                            vec![0u8, u8::try_from(c::LOCATION_MZONE).expect("small"), 0, 0]
                        }
                        c::MSG_SELECT_CARD | c::MSG_SELECT_TRIBUTE => first_cards(frame),
                        c::MSG_SELECT_BATTLECMD => 3i32.to_le_bytes().to_vec(),
                        c::MSG_SELECT_EFFECTYN | c::MSG_SELECT_YESNO => {
                            1i32.to_le_bytes().to_vec() // yes
                        }
                        other => panic!("flag {flag:#x}: unexpected prompt {other}"),
                    };
                    d.respond(&answer);
                }
                crate::Status::End => {
                    ended = true;
                    break;
                }
            }
            if ended {
                break;
            }
        }
        assert!(summoned, "flag {flag:#x}: the monster was never summoned");
        assert!(
            ended,
            "flag {flag:#x}: the duel did not end within 500 iterations"
        );
        assert_eq!(d.error(), None, "flag {flag:#x}");
        let logged = log.borrow().clone();
        assert!(logged.is_empty(), "flag {flag:#x}: {logged:?}");
        // the effect was offered by a free-chain window and activated from it
        assert!(
            ran(&mut d) >= 1,
            "flag {flag:#x}: the ignition effect never ran"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_player_effect_lets_monsters_attack_from_defense() {
    // Chillin' Outback
    let mut d = at_startup(
        Location::MZONE,
        &format!(
            "local e = effect({FIELD}, {code}); e:SetTargetRange(4, 0); Duel.RegisterEffect(e, 0)
             function startup() ran = c0:IsHasEffect({code}) and 1 or 0 end",
            code = c::EFFECT_DEFENSE_ATTACK
        ),
    );
    assert_eq!(ran(&mut d), 1);
}

/// The `QUERY_MD_LINKS` answer of `c0`'s or `c1`'s zone: closed zones, sealed, source sequences.
fn links(d: &mut Duel, location: u8, sequence: u32) -> (u32, u8, Vec<(u8, u32)>) {
    let q = d
        .query_card(
            0,
            u32::from(location),
            sequence,
            crate::card::QUERY_MD_LINKS,
        )
        .expect("a card");
    let u32_at = |i: usize| u32::from_le_bytes(q[i..i + 4].try_into().unwrap());
    let at = (0..q.len() - 4)
        .find(|&i| u32_at(i) == crate::card::QUERY_MD_LINKS)
        .expect("the links field");
    let n = u32_at(at + 9) as usize;
    let sources = (0..n)
        .map(|k| (q[at + 13 + k * 10 + 1], u32_at(at + 13 + k * 10 + 2)))
        .collect();
    (u32_at(at + 4), q[at + 8], sources)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_md_links_name_field_stat_sources_and_closed_zones() {
    let mut d = at_startup(
        Location::MZONE,
        &format!(
            "local e = effect({FIELD}, {atk}); e:SetRange({mz}); e:SetTargetRange({mz}, 0); e:SetValue(400)
             c0:RegisterEffect(e)
             local own = effect({SINGLE}, {atk}); own:SetProperty({range}); own:SetRange({mz}); own:SetValue(100)
             c1:RegisterEffect(own)
             local z = effect({FIELD}, {closed}); z:SetRange({mz}); z:SetValue(0x100)
             c0:RegisterEffect(z)",
            atk = c::EFFECT_UPDATE_ATTACK,
            closed = c::EFFECT_DISABLE_FIELD,
            mz = c::LOCATION_MZONE,
            range = 0x2_0000, // EFFECT_FLAG_SINGLE_RANGE
        ),
    );
    // c0's field effect reaches itself and c1; c1's own single boost is not a source
    assert_eq!(
        links(&mut d, field::MZONE, 0),
        (0x100, 0, vec![(field::MZONE, 0)])
    );
    assert_eq!(
        links(&mut d, field::MZONE, 3),
        (0, 0, vec![(field::MZONE, 0)])
    );
}

/// The sealed bits of a set card in `c0`'s Spell & Trap Zone under the locks `script` puts up, the card's own
/// type being `kind`.
fn sealed(kind: u64, script: &str) -> u8 {
    let mut d = play(
        1,
        Location::SZONE,
        Position::FACEDOWN_DEFENSE,
        &format!(
            "local a = effect({act}, {chain}); c0:RegisterEffect(a)
             {script}",
            act = c::EFFECT_TYPE_ACTIVATE,
            chain = c::EVENT_FREE_CHAIN,
        ),
        &[],
        0,
    );
    d.cards[0].data.card_type = kind as u32;
    let got = links(&mut d, field::SZONE, 0).1;
    // Asked again, the same: the card is as it was.
    assert_eq!(links(&mut d, field::SZONE, 0).1, got);
    assert_eq!(d.cards[0].data.code, 1);
    assert_eq!(d.cards[0].data.card_type, kind as u32);
    got
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_lock_on_every_set_card_is_told_to_both_players() {
    use crate::card::{MD_SEALED as OWN, MD_SEALED_PUBLIC as PUBLIC};
    let kinds = [
        c::TYPE_SPELL,
        c::TYPE_TRAP,
        c::TYPE_TRAP | c::TYPE_COUNTER,
        c::TYPE_SPELL | c::TYPE_QUICKPLAY,
    ];
    // From a monster: a `CANNOT_TRIGGER` on face-down cards, and a `CANNOT_ACTIVATE` judging the activation.
    let trigger = format!(
        "local b = Effect.CreateEffect(c1); b:SetType({FIELD}); b:SetCode({}); b:SetProperty({})
         b:SetRange({mz}); b:SetTargetRange({sz}, {sz}); b:SetTarget(function(e, c) return c:IsFacedown() end)
         c1:RegisterEffect(b)",
        c::EFFECT_CANNOT_TRIGGER,
        0x100, // EFFECT_FLAG_SET_AVAILABLE
        mz = c::LOCATION_MZONE,
        sz = c::LOCATION_SZONE,
    );
    let bar = |value: &str| {
        format!(
            "local b = Effect.CreateEffect(c1); b:SetType({FIELD}); b:SetCode({}); b:SetProperty({})
             b:SetRange({mz}); b:SetTargetRange(1, 1); b:SetValue({value})
             c1:RegisterEffect(b)",
            c::EFFECT_CANNOT_ACTIVATE,
            0x800, // EFFECT_FLAG_PLAYER_TARGET
            mz = c::LOCATION_MZONE,
        )
    };
    let set = bar(&format!(
        "function(e, re) return re:IsHasType({}) and re:GetHandler():IsFacedown() end",
        c::EFFECT_TYPE_ACTIVATE
    ));
    let traps = bar(&format!(
        "function(e, re) return re:GetHandler():IsType({}) end",
        c::TYPE_TRAP
    ));
    let by_name = bar("function(e, re) return re:GetHandler():IsCode(1) end");
    for kind in kinds {
        assert_eq!(sealed(kind, ""), 0);
        assert_eq!(sealed(kind, &trigger), OWN | PUBLIC, "{kind:#x}");
        assert_eq!(sealed(kind, &set), OWN | PUBLIC, "{kind:#x}");
        // A lock that reads the card is its owner's alone to see.
        let own = if kind & c::TYPE_TRAP != 0 { OWN } else { 0 };
        assert_eq!(sealed(kind, &traps), own, "{kind:#x}");
        assert_eq!(sealed(kind, &by_name), OWN, "{kind:#x}");
    }
    // What the card's script table holds (`listed_names` and the like) is out of the probe's sight.
    let listed = format!(
        "getmetatable(c0).marked = true
         assert(getmetatable(c0) ~= Card)
         {}",
        bar("function(e, re) return re:GetHandler().marked == true end")
    );
    assert_eq!(sealed(c::TYPE_TRAP, &listed), OWN);
    // The card's own restriction is its owner's alone too.
    let own = format!(
        "local b = effect({SINGLE}, {}); c0:RegisterEffect(b)",
        c::EFFECT_CANNOT_TRIGGER
    );
    assert_eq!(sealed(c::TYPE_TRAP, &own), OWN);
    // A negated lock is no lock.
    let negated = format!(
        "{trigger}
         local n = effect({SINGLE}, {}); c1:RegisterEffect(n)
         function startup() Duel.AdjustInstantly(c1) end",
        c::EFFECT_DISABLE
    );
    assert_eq!(sealed(c::TYPE_TRAP, &negated), 0);
}

/// The prompts and link announcements of one Main Phase in which player 1 has an Ignition Effect with the target
/// function body `target`; `answers` answers them in turn.
fn first_choice_log(target: &str, answers: &[i32]) -> (Vec<u64>, Duel) {
    let (log, _, d) = target_run(target, answers);
    (log, d)
}

/// Paying to activate is marked as a cost, paying while the effect resolves is not, and Life Points lost by an effect
/// are told apart from Life Points that become a value (md A44).
#[test]
fn life_points_say_why_they_go_down() {
    let (_, tells, d) = target_run(
        "Duel.PayLPCost(tp,500)
         e:SetOperation(function(e,tp)
             Duel.PayLPCost(tp,300)
             Duel.MdLoseLP(tp,0)
             Duel.MdLoseLP(tp,200)
             Duel.SetLP(tp,400)
             Duel.MdLoseLP(tp,1000)
         end)",
        &[5],
    );
    let lp = |kind: u64, n: u32| {
        let mut m = vec![kind as u8, 0];
        m.extend(n.to_le_bytes());
        m
    };
    assert!(d.error().is_none(), "{:?}", d.error());
    assert_eq!(
        tells,
        [
            vec![c::MSG_COST_MARK as u8],
            lp(c::MSG_PAY_LPCOST, 500),
            lp(c::MSG_PAY_LPCOST, 300),
            lp(c::MSG_LP_LOST, 200),
            lp(c::MSG_LPUPDATE, 7000),
            lp(c::MSG_LPUPDATE, 400),
            lp(c::MSG_LP_LOST, 1000),
            lp(c::MSG_LPUPDATE, 0),
        ]
    );
}

/// Groups collected while the choice is looked for do not end the look.
#[test]
fn a_choice_is_found_while_garbage_is_collected() {
    let (log, d) = first_choice_log(
        "for i=1,20000 do Group.CreateGroup() end
         Duel.MdOptions(10,20|1<<62,30)
         chosen = Duel.SelectOption(tp,10,30)",
        &[5, 1],
    );
    assert!(d.error().is_none(), "{:?}", d.error());
    assert!(log.contains(&c::MSG_SELECT_FIRST), "{log:?}");
}

/// A flag effect registered before the choice (a cost that may be paid once per Chain) does not hide it, and is
/// registered once when the effect is activated. A script that looks at the flag first keeps its question where it is
/// (md A49).
#[test]
fn a_flag_registered_before_the_choice_does_not_hide_it() {
    let run = |between: &str| {
        let script = format!(
            "Duel.RegisterFlagEffect(tp,77,RESET_CHAIN or 0,0,1)
             c0:RegisterFlagEffect(78,0,0,1)
             {between}
             Duel.MdOptions(10,20|1<<62,30)
             chosen = Duel.SelectOption(tp,10,30)
             assert(Duel.GetFlagEffect(tp,77)==1 and c0:GetFlagEffect(78)==1)"
        );
        let (log, d) = first_choice_log(&script, &[5, 1]);
        assert!(d.error().is_none(), "{:?}", d.error());
        log.contains(&c::MSG_SELECT_FIRST)
    };
    assert!(run(""));
    assert!(!run("Duel.GetFlagEffect(tp,77)"));
    assert!(!run("c0:GetFlagEffectLabel(78)"));
    // a mark on a card can be counted and taken back
    assert!(run("assert(c0:GetFlagEffect(78)==1)"));
    assert!(run(
        "c0:RegisterFlagEffect(1,0,0,0); c0:ResetFlagEffect(1); assert(c0:GetFlagEffect(1)==0)"
    ));
}

/// The look for the choice may change the groups it makes itself, and no other (md A49).
#[test]
fn the_look_changes_only_its_own_groups() {
    let run = |before: &str, target: &str| {
        let script = format!(
            "{before}
             {target}:AddCard(c0); {target}:RemoveCard(c0)
             Duel.MdOptions(10,20|1<<62,30)
             chosen = Duel.SelectOption(tp,10,30)"
        );
        let kept = "kept = Group.CreateGroup(); kept:KeepAlive()";
        let (log, _, _, d) = run_ignition(kept, &script, &[5, 1], 1);
        assert!(d.error().is_none(), "{:?}", d.error());
        log.contains(&c::MSG_SELECT_FIRST)
    };
    assert!(run("local g = Duel.GetFieldGroup(tp,4,0):Clone()", "g"));
    assert!(!run("", "kept"));
}

/// An optional trigger that opens with a choice tells its options before it is offered, and the choice is asked once it
/// is picked, with a way back to the offer (md A48).
#[test]
fn a_trigger_tells_the_choice_it_opens_with() {
    let trigger = format!(
        "local t = Effect.CreateEffect(c0)
         t:SetType({}); t:SetCode({}); t:SetRange({}); t:SetCountLimit(1)
         t:SetTarget(function(e,tp,eg,ep,ev,re,r,rp,chk)
             if chk==0 then return true end
             Duel.MdOptions(10,20|1<<62,30)
             chosen = Duel.SelectOption(tp,10,30)
         end)
         c0:RegisterEffect(t)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_PHASE | c::PHASE_STANDBY,
        c::LOCATION_MZONE,
    );
    let offer = [c::MSG_TRIGGER_CHOICES, c::MSG_SELECT_EFFECTYN];
    let (log, _, mut d) = option_run(&trigger, "", &[1, c::ASK_BACK, 1, 2]);
    assert_eq!(log[..2], offer);
    assert_eq!(log[2], c::MSG_SELECT_FIRST);
    assert_eq!(log[3..5], offer, "back to the offer");
    assert_eq!(log[5..7], [c::MSG_SELECT_FIRST, c::MSG_CHAINING]);
    assert_eq!(d.script_global_integer("chosen"), Some(1));
    // Declined, it is over.
    let (log, _, _) = option_run(&trigger, "", &[0]);
    assert_eq!(log[..2], offer);
    assert!(!log.contains(&c::MSG_SELECT_FIRST));
}

/// [`first_choice_log`] with what the script tells (`MSG_ASKER`, `MSG_DECK_ORDERED`, `MSG_DIE_CHANGED`) and the changes
/// of Life Points.
fn target_run(target: &str, answers: &[i32]) -> (Vec<u64>, Vec<Vec<u8>>, Duel) {
    let (log, _, tells, d) = run_ignition("", target, answers, 1);
    (log, tells, d)
}

/// The descriptions of the one-option questions, with cards in the Deck and hand; `before` runs at the start.
fn option_run(before: &str, target: &str, answers: &[i32]) -> (Vec<u64>, Vec<u64>, Duel) {
    let (log, asked, _, d) = run_ignition(before, target, answers, 8);
    (log, asked, d)
}

type Run = (Vec<u64>, Vec<u64>, Vec<Vec<u8>>, Duel);

fn run_ignition(before: &str, target: &str, answers: &[i32], deck: u32) -> Run {
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT)
        .card(NewCard {
            team: Player::One,
            duelist: 0,
            controller: Player::One,
            code: 1,
            location: Location::MZONE,
            sequence: 0,
            position: Position::FACEUP_ATTACK,
        });
    for sequence in 0..deck {
        b = b.card(NewCard {
            team: Player::One,
            duelist: 0,
            controller: Player::One,
            code: 3,
            location: Location::DECK,
            sequence,
            position: Position::FACEDOWN_DEFENSE,
        });
    }
    let mut d = b.build().unwrap();
    let h = d.cards[0].lua.clone();
    d.lua_mut().set_global_object("c0", &h);
    let src = format!(
        "chosen, label, depth = -1, -1, -1
         local e = Effect.CreateEffect(c0)
         e:SetType({ignition}); e:SetRange({mzone}); e:SetCountLimit(1); e:SetLabel(7)
         e:SetTarget(function(e,tp,eg,ep,ev,re,r,rp,chk)
             if chk==0 then label = e:GetLabel() return true end
             {target}
             depth = Duel.GetCurrentChain()
         end)
         c0:RegisterEffect(e)
         {before}",
        ignition = c::EFFECT_TYPE_IGNITION,
        mzone = c::LOCATION_MZONE,
    );
    assert!(d.load_script("=t", src.as_bytes()), "{:?}", d.error());
    d.start();
    let (mut log, mut tells, mut answers) = (Vec::new(), Vec::new(), answers.iter());
    let mut boxes = Vec::new();
    for _ in 0..300 {
        let status = d.process();
        let mut asked = 0;
        let mut boxed = false;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            let kind = u64::from(f[0]);
            asked = kind;
            boxed = kind == c::MSG_SELECT_OPTION && f[2] == 1;
            if boxed {
                boxes.push(u64::from_le_bytes(f[3..11].try_into().unwrap()));
            }
            if [
                c::MSG_ASKER,
                c::MSG_DECK_ORDERED,
                c::MSG_DIE_CHANGED,
                c::MSG_COST_MARK,
                c::MSG_PAY_LPCOST,
                c::MSG_LP_LOST,
                c::MSG_LPUPDATE,
            ]
            .contains(&kind)
            {
                tells.push(f.to_vec());
            }
            if [
                c::MSG_RETRY,
                c::MSG_SELECT_IDLECMD,
                c::MSG_SELECT_OPTION,
                c::MSG_SELECT_FIRST,
                c::MSG_SELECT_EFFECTYN,
                c::MSG_TRIGGER_CHOICES,
                c::MSG_CHAINING,
                c::MSG_HINT,
            ]
            .contains(&kind)
                && !(kind == c::MSG_HINT && f[1] != 101)
            {
                log.push(kind);
            }
            if kind == c::MSG_SELECT_FIRST {
                // player, placed, code, location, then the three options and which are open
                assert_eq!(
                    (f[1], f[3], f[8], f[17]),
                    (0, 1, c::LOCATION_MZONE as u8, 3)
                );
                assert_eq!(f[2] == 1, log.contains(&c::MSG_CHAINING));
                let options: Vec<(u8, u8)> = f[18..].chunks(9).map(|o| (o[0], o[8])).collect();
                assert_eq!(options, [(10, 1), (20, 0), (30, 1)]);
            }
        }
        match status {
            crate::Status::Continue => {}
            // nobody has a response
            crate::Status::Awaiting if asked == c::MSG_SELECT_CHAIN => {
                d.respond(&(-1i32).to_le_bytes());
            }
            // the box of one option
            crate::Status::Awaiting if boxed => d.respond(&0i32.to_le_bytes()),
            crate::Status::Awaiting => match answers.next() {
                Some(a) => d.respond(&a.to_le_bytes()),
                None => break,
            },
            _ => break,
        }
    }
    assert_eq!(d.error(), None);
    (log, boxes, tells, d)
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_script_tells_who_asks_and_what_it_changes() {
    const ACTIVATE: i32 = 5;
    let tells = |target: &str, answers: &[i32]| -> Vec<Vec<u8>> {
        let answers: Vec<i32> = std::iter::once(ACTIVATE)
            .chain(answers.iter().copied())
            .collect();
        let life = [c::MSG_COST_MARK, c::MSG_PAY_LPCOST, c::MSG_LPUPDATE];
        let mut told = target_run(target, &answers).1;
        told.retain(|m| !life.contains(&u64::from(m[0])));
        told
    };
    let asker = [c::MSG_ASKER as u8, 1, 0, 0, 0].to_vec();
    for ask in [
        "Duel.SelectOption(tp,10,30)",
        "Duel.AnnounceNumber(tp,1,2)",
        "Duel.AnnounceLevel(tp,1,2)",
        "Duel.AnnounceCoin(tp)",
    ] {
        let paid = format!("Duel.PayLPCost(tp,100) {ask}");
        assert_eq!(tells(&paid, &[0]), [asker.clone()], "{ask}");
    }
    // An answer given before the activation is told where the script asks.
    let first = "Duel.MdOptions(10,20|1<<62,30) Duel.SelectOption(tp,10,30)";
    assert_eq!(tells(first, &[0]), [asker.clone()]);
    // One card has no order.
    let ordered = [c::MSG_DECK_ORDERED as u8, 0, 1, 0, 0, 0].to_vec();
    let deck = "for i=1,2 do Debug.AddCard(3,0,0,0x1,0,0x8) end ";
    let sort = |n: u8| format!("{deck} Duel.SortDecktop(tp,tp,{n})");
    assert_eq!(tells(&sort(1), &[-1]), [asker.clone()]);
    assert_eq!(tells(&sort(3), &[-1]), [asker, ordered]);
    // A die: only a changed one.
    let die = |new: &str| format!("local d=Duel.TossDice(tp,1) Duel.SetDiceResult({new})");
    assert!(tells(&die("d"), &[]).is_empty());
    let [changed] = &tells(&die("d%6+1"), &[])[..] else {
        panic!("one die changed");
    };
    assert_eq!(changed[..2], [c::MSG_DIE_CHANGED as u8, 0]);
    assert_eq!(changed[3], changed[2] % 6 + 1);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_choice_an_activation_opens_with_is_asked_first() {
    use c::{
        MSG_CHAINING as CHAINING, MSG_HINT as HINT, MSG_RETRY as RETRY, MSG_SELECT_FIRST as FIRST,
        MSG_SELECT_IDLECMD as IDLE, MSG_SELECT_OPTION as OPTION,
    };
    const ACTIVATE: i32 = 5;
    let get = |d: &mut Duel, name| d.script_global_integer(name).unwrap();
    let choice = "Duel.Hint(101,tp,5) e:SetLabel(9) Duel.SetTargetParam(4)
                  Duel.MdOptions(10,20|1<<62,30) chosen = Duel.SelectOption(tp,10,30)";

    // Back: the same prompt, the effect still unused and nothing written; then a closed option, then an open one.
    let (log, mut d) = first_choice_log(choice, &[ACTIVATE, c::ASK_BACK, ACTIVATE, 1, 2]);
    assert_eq!(log[..6], [IDLE, FIRST, IDLE, FIRST, RETRY, CHAINING]);
    assert_eq!(log[6..], [HINT, IDLE]);
    assert_eq!((get(&mut d, "chosen"), get(&mut d, "depth")), (1, 1));
    let (_, mut d) = first_choice_log(choice, &[ACTIVATE, c::ASK_BACK]);
    assert_eq!((get(&mut d, "chosen"), get(&mut d, "label")), (-1, 7));

    // Later: the activation asks itself.
    let (log, mut d) = first_choice_log(choice, &[ACTIVATE, c::ASK_LATER, 0]);
    assert_eq!(log, [IDLE, FIRST, CHAINING, HINT, OPTION, IDLE]);
    assert_eq!(get(&mut d, "chosen"), 0);

    // The activation asks with the closed option too, which stays closed; there is no way back.
    let answers = [ACTIVATE, c::ASK_PLACED, c::ASK_BACK, 1, 2];
    let (log, mut d) = first_choice_log(choice, &answers);
    assert_eq!(log[..6], [IDLE, FIRST, CHAINING, HINT, FIRST, RETRY]);
    assert_eq!(log[6..], [RETRY, IDLE]);
    assert_eq!(get(&mut d, "chosen"), 1);

    // Something is done before the choice: it is not asked first, and not done twice.
    let paid = format!("Duel.PayLPCost(tp,100) {choice}");
    let (log, d) = first_choice_log(&paid, &[ACTIVATE, 0]);
    assert_eq!(log, [IDLE, CHAINING, HINT, OPTION, IDLE]);
    assert_eq!(d.field.players[0].lp, 7900);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_pick_that_finds_nothing_is_said() {
    const ACTIVATE: i32 = 5;
    /// The description of the box: `1 << 62 | places << 16 | text`.
    fn said(place: u64, text: u64) -> u64 {
        1 << 62 | place << 16 | text
    }
    let boxes = |rule: &str, operation: &str| -> Vec<u64> {
        let target = format!("e:SetOperation(function(e,tp) {operation} finished = 1 end)");
        let (_, asked, mut d) = option_run(&format!("{rule} finished = 0"), &target, &[ACTIVATE]);
        // The box holds the operation, and it goes on after it.
        assert_eq!(
            d.script_global_integer("finished").unwrap(),
            1,
            "{operation}"
        );
        asked
    };
    let none = "function() return false end";
    let pick = |places: u64, hint: u64| {
        format!(
            "Duel.Hint({},tp,{hint}) local g=Duel.SelectMatchingCard(tp,{none},tp,{places},0,1,1,nil)
             assert(#g==0)",
            c::HINT_SELECTMSG
        )
    };
    let (deck, hand) = (c::LOCATION_DECK, c::LOCATION_HAND);
    assert_eq!(boxes("", &pick(deck, 506)), [said(deck, 21)]);
    assert_eq!(boxes("", &pick(deck, 504)), [said(deck, 13)]);
    assert_eq!(boxes("", &pick(deck, 509)), [said(deck, 290)]);
    assert_eq!(boxes("", &pick(hand, 504)), [said(hand, 339)]);
    assert_eq!(boxes("", &pick(hand | deck, 504)), [said(hand | deck, 13)]);
    // An empty Deck is plain to see.
    let emptied = format!("Duel.SendtoGrave(Duel.GetFieldGroup(tp,{deck},0),0x40)");
    let both = format!("{emptied} {}", pick(hand | deck, 504));
    assert!(boxes("", &format!("{emptied} {}", pick(deck, 504))).is_empty());
    assert_eq!(boxes("", &both), [said(hand, 339)]);
    // The script says it, for places or for a group it searched.
    assert_eq!(
        boxes("", &format!("Duel.MdNothing(tp,{deck},-17)")),
        [said(deck, 17)]
    );
    let group = |player: &str| {
        format!(
            "local g=Duel.GetMatchingGroup({none},{player},{deck},0,nil) Duel.MdNothing(tp,g,506)"
        )
    };
    assert_eq!(boxes("", &group("tp")), [said(deck, 21)]);
    assert!(boxes("", &group("1-tp")).is_empty());

    // The script counts its cards itself.
    let count = |f: &str| format!("local g=Duel.GetMatchingGroup({f},tp,{deck},0,nil)");
    let rule = |need: u32, how: &str| format!("Duel.MdPickRule(1,{need},506,'{how}','-')");
    let short = |rule: &str, op: &str| boxes(rule, op).len();
    assert_eq!(boxes(&rule(1, "cards"), &count(none)), [said(deck, 21)]);
    assert_eq!(short(&rule(1, "cards"), &count("nil")), 0);
    assert_eq!(short(&rule(9, "cards"), &count("nil")), 1);
    assert_eq!(short(&rule(1, "code"), &count("nil")), 0);
    // The cards share one name.
    assert_eq!(short(&rule(2, "code"), &count("nil")), 1);
    // The smallest search counts, or the last.
    let two = format!("{} {}", count(none), count("nil"));
    assert_eq!(short(&rule(1, "each"), &two), 1);
    assert_eq!(short(&rule(1, "cards"), &two), 0);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_player_effect_shows_what_its_cards_rule_names() {
    const ACTIVATE: i32 = 5;
    let shown = |rule: &str, target: &str, operation: &str| -> Vec<Option<(u8, u64)>> {
        let target = format!(
            "{target} e:SetOperation(function(e,tp)
                 local function left(set)
                     local x=Effect.CreateEffect(e:GetHandler()); x:SetType({field}); x:SetProperty(0x800)
                     x:SetCode(22); x:SetTargetRange(1,0); x:SetReset(0x40000200); set(x)
                     Duel.RegisterEffect(x,tp)
                 end
                 {operation}
             end)",
            field = c::EFFECT_TYPE_FIELD
        );
        let (_, _, mut d) = option_run(&format!("Duel.MdShowRule(1,{rule})"), &target, &[ACTIVATE]);
        d.query_player_effects().iter().map(|e| e.shown).collect()
    };
    let one = |rule: &str, target: &str, operation: &str| {
        let list = shown(rule, target, operation);
        assert_eq!(list.len(), 1, "{rule}: {list:?}");
        list[0]
    };
    let labels = "left(function(x) x:SetLabel(6,8) x:SetValue(12) end)";
    let plain = "left(function(x) end)";
    assert_eq!(one("4,'L',''", "", labels), Some((4, 6)));
    assert_eq!(one("4,'M',''", "", labels), Some((4, 8)));
    assert_eq!(one("4,'D',''", "", labels), Some((4, 5)));
    assert_eq!(one("2,'V',''", "", labels), Some((2, 12)));
    assert_eq!(
        one("3,'P',''", "Duel.SetTargetParam(9)", plain),
        Some((3, 9))
    );
    assert_eq!(one("1,'E',''", "e:SetLabel(3)", plain), Some((1, 3)));
    // Nothing answered, nothing declared.
    assert_eq!(one("3,'R',''", "", plain), None);
    assert_eq!(one("4,'L',''", "", plain), None);
    // The word for a choice, also for the first one, 0.
    assert_eq!(
        one("6,'E','0:440,1:441'", "e:SetLabel(0)", plain),
        Some((6, 440))
    );
    assert_eq!(one("6,'E','0:440,1:441'", "e:SetLabel(7)", plain), None);
    // A resolution shows one value, whichever effect it leaves.
    let two = format!("{labels} left(function(x) x:SetLabel(7) end)");
    let list = shown("4,'L',''", "", &two);
    assert!(list.iter().all(|&s| s == Some((4, 6))), "{list:?}");
    // No card was picked.
    assert_eq!(one("3,'S',''", "", plain), None);
}

/// [`Data`] with the script of [`SPELL`] or [`TRAP`].
struct Spell(String);
impl Host for Spell {
    fn card_data(&mut self, code: u32) -> Option<CardData> {
        Data.card_data(code)
    }
    fn load_script(&mut self, name: &str) -> Option<Cow<'_, [u8]>> {
        let ours = [SPELL, TRAP, IMMUNE].map(|k| format!("c{k}.lua"));
        (ours.iter().any(|n| n == name)
            && self.0.contains(&name.replace(".lua", ".initial_effect")))
        .then(|| Cow::Borrowed(self.0.as_bytes()))
    }
}

/// An answer of [`original_run`]: the first card of a `MSG_SELECT_CARD`.
const FIRST_CARD: i32 = i32::MAX;
const SECOND_CARD: i32 = i32::MAX - 1;

/// A duel by the original's rules with `cards` of player 1 (code, location, sequence; `c0`, `c1`, ... in the script) that
/// goes on until the answers are used up: what was asked and told, and the duel. `ZONE` picks the first free zone.
fn original_run(
    cards: &[(u32, Location, u32)],
    script: &str,
    spell: &str,
    answers: &[i32],
) -> (Vec<Vec<u8>>, Duel) {
    let mut b = Duel::builder(Spell(spell.into()))
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_MD_POSITION_FIRST);
    let deck = (0..8).map(|i| (3, Location::DECK, i));
    for (code, location, sequence) in cards.iter().copied().chain(deck) {
        b = b.card(NewCard {
            team: Player::One,
            duelist: 0,
            controller: Player::One,
            code,
            location,
            sequence,
            position: if location == Location::MZONE && code != HIDDEN {
                Position::FACEUP_ATTACK
            } else {
                Position::FACEDOWN_DEFENSE
            },
        });
    }
    let mut d = b.build().unwrap();
    for i in 0..cards.len() {
        let h = d.cards[i].lua.clone();
        d.lua_mut().set_global_object(&format!("c{i}"), &h);
    }
    let src = format!(
        "used = 0
         function effect(card, kind, code, range, number, more)
             local e = Effect.CreateEffect(card); e:SetType(kind); e:SetCode(code)
             if range then e:SetRange(range) end
             e:SetDescription(number)
             e:SetOperation(function() used = used * 10 + number end)
             if more then more(e) end
             card:RegisterEffect(e)
         end
         {script}"
    );
    assert!(d.load_script("=t", src.as_bytes()), "{:?}", d.error());
    d.start();
    let (mut log, mut answers) = (Vec::new(), answers.iter());
    for _ in 0..300 {
        let status = d.process();
        let mut last = Vec::new();
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = f.to_vec();
            log.push(last.clone());
        }
        match status {
            crate::Status::Continue => {}
            crate::Status::Awaiting if u64::from(last[0]) == c::MSG_SELECT_PLACE => {
                // the first zone, one of the player's if the flag leaves it open, a Monster Zone before the others
                let other = last[3..5] == [0xff; 2];
                let (player, flag) = (
                    last[1] ^ u8::from(other),
                    &last[3 + usize::from(other) * 2..],
                );
                let zone = if flag[0] != 0xff {
                    c::LOCATION_MZONE
                } else {
                    field::SZONE as _
                };
                let free = flag[usize::from(flag[0] == 0xff)].trailing_ones();
                d.respond(&[player, zone as u8, free as u8]);
            }
            // nothing to respond with
            crate::Status::Awaiting
                if u64::from(last[0]) == c::MSG_SELECT_CHAIN && last[12..16] == [0; 4] =>
            {
                d.respond(&(-1i32).to_le_bytes());
            }
            crate::Status::Awaiting => match answers.next() {
                Some(&FIRST_CARD) => d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
                Some(&SECOND_CARD) => d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]),
                Some(a) => d.respond(&a.to_le_bytes()),
                None => break,
            },
            _ => break,
        }
    }
    assert_eq!(d.error(), None);
    (log, d)
}

/// The messages of `kinds`, in order.
fn of_kinds(log: &[Vec<u8>], kinds: &[u64]) -> Vec<u64> {
    let kind = |f: &Vec<u8>| u64::from(f[0]);
    log.iter().map(kind).filter(|k| kinds.contains(k)).collect()
}

/// Which effect of a Spell is used is asked once it is in its zone, with no way back (md A45).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_effect_of_a_placed_card_is_chosen_there() {
    use c::{
        MSG_CHAINING as CHAINING, MSG_MOVE as MOVE, MSG_RETRY as RETRY, MSG_SELECT_FIRST as FIRST,
    };
    let spell = format!(
        "function c{SPELL}.initial_effect(c)
             for number = 1, 3 do
                 local e = Effect.CreateEffect(c); e:SetType({activate}); e:SetCode({free})
                 e:SetDescription(number)
                 if number == 2 then e:SetCondition(function() return false end) end
                 e:SetOperation(function() used = used * 10 + number end)
                 c:RegisterEffect(e)
             end
         end",
        activate = c::EFFECT_TYPE_ACTIVATE,
        free = c::EVENT_FREE_CHAIN,
    );
    let run = |answers: &[i32]| original_run(&[(SPELL, Location::HAND, 0)], "", &spell, answers);
    let kinds = [CHAINING, MOVE, RETRY, FIRST];
    let used = |d: &mut Duel| d.script_global_integer("used").unwrap();

    // not to be left, not with the closed one
    let (log, mut d) = run(&[c::ASK_WHICH | 5, c::ASK_BACK, 1, 2]);
    let order = of_kinds(&log, &kinds);
    let from = order.iter().position(|&k| k == FIRST).unwrap();
    assert_eq!(
        order[from - 1..from + 4],
        [MOVE, FIRST, RETRY, RETRY, CHAINING]
    );
    assert_eq!(used(&mut d), 3);
    let asked = log.iter().find(|f| u64::from(f[0]) == FIRST).unwrap();
    let options: Vec<(u8, u8)> = asked[18..].chunks(9).map(|o| (o[0], o[8])).collect();
    assert_eq!(options, [(1, 1), (2, 0), (3, 1)]);
    // named by the answer: as before
    let (log, mut d) = run(&[5]);
    assert!(!of_kinds(&log, &kinds).contains(&FIRST));
    assert_eq!(used(&mut d), 1);
}

/// A question with one answer is not asked, unless closed options stand beside it (md A67).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_question_with_one_answer_is_not_asked() {
    let asked_in = |place: &str, question: &str| {
        let script = format!(
            "effect(c0,{},0,{},9,function(e)
                 {place}
             end)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE
        );
        let (log, mut d) = original_run(&[(11, Location::MZONE, 0)], &script, "", &[5, 0]);
        assert_eq!(d.script_global_integer("used").unwrap(), 1, "{question}");
        of_kinds(&log, &[c::MSG_SELECT_OPTION, c::MSG_ANNOUNCE_NUMBER]).len()
    };
    let asked = |question: &str| {
        let place = format!("e:SetOperation(function(e,tp) {question} used = 1 end)");
        asked_in(&place, question)
    };
    assert_eq!(asked("assert(Duel.SelectOption(tp,20)==0)"), 0);
    assert_eq!(asked("assert(Duel.AnnounceNumber(tp,4)==4)"), 1);
    assert_eq!(asked("assert(Duel.AnnounceNumberRange(tp,4,4)==4)"), 0);
    // a Level or one of some named numbers is asked for all the same (md A85)
    assert_eq!(asked("assert(Duel.AnnounceLevel(tp,4,5,5)==4)"), 1);
    assert_eq!(asked("Duel.SelectOption(tp,20,30)"), 1);
    assert_eq!(asked("Duel.AnnounceNumber(tp,4,5)"), 1);
    // the number of a cost, while the effect is activated, is asked for all the same (md A83)
    let number = "assert(Duel.AnnounceNumberRange(tp,4,4)==4)";
    let target = format!(
        "e:SetTarget(function(e,tp,eg,ep,ev,re,r,rp,chk)
             if chk==0 then return true end {number}
         end)
         e:SetOperation(function() used = 1 end)"
    );
    assert_eq!(asked_in(&target, number), 1);
    let closed = "Duel.MdOptions(20,30|1<<62) Duel.SelectOption(tp,20)";
    assert_eq!(asked(closed), 1);
}

/// Which effect of a Set Trap is used is asked in a response window too, when only one of them can be used.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_effect_of_a_set_trap_is_chosen_in_a_window() {
    let run = |before: &[i32], closed: u32| {
        let trap = format!(
            "function c{TRAP}.initial_effect(c)
                 for number = 1, 2 do
                     local e = Effect.CreateEffect(c); e:SetType({}); e:SetCode({})
                     e:SetDescription(number); e:SetCountLimit(1,7,{})
                     if number == {closed} then e:SetCondition(function() return false end) end
                     e:SetOperation(function(e, tp) used = used * 10 + number + tp * 100 end)
                     c:RegisterEffect(e)
                 end
             end",
            c::EFFECT_TYPE_ACTIVATE,
            c::EVENT_FREE_CHAIN,
            c::EFFECT_COUNT_CODE_OATH,
        );
        let script = format!(
            "effect(c1,{},0,{},9,function(e) e:SetCountLimit(1) end)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE
        );
        let cards = [(TRAP, Location::SZONE, 0), (11, Location::MZONE, 0)];
        let open = 2 - i32::from(closed == 2) - 1;
        let answers = [before, &[c::ASK_WHICH, open]].concat();
        original_run(&cards, &script, &trap, &answers)
    };
    // in the Draw Phase, and in answer to an effect of the Main Phase
    let chained = [-1, -1, 5];
    for (before, closed, used) in [
        (&[][..], 0, 2),
        (&[], 1, 2),
        (&[], 2, 1),
        (&chained, 0, 29),
        (&chained, 1, 29),
        (&chained, 2, 19),
    ] {
        let (log, mut d) = run(before, closed);
        let asked = of_kinds(&log, &[c::MSG_SELECT_FIRST]);
        assert_eq!(asked.len(), 1, "{closed}");
        assert_eq!(d.script_global_integer("used").unwrap(), used, "{closed}");
    }
}

/// An effect the card has in another place is no closed choice beside the one offered (md A66).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_of_another_place_is_not_a_closed_choice() {
    let closed = |second: u64| {
        let spell = format!(
            "function c{SPELL}.initial_effect(c)
                 for number, range in ipairs{{{hand},{second}}} do
                     local e = Effect.CreateEffect(c); e:SetType({ignition}); e:SetRange(range)
                     e:SetDescription(number)
                     if number == 2 then e:SetCondition(function() return false end) end
                     c:RegisterEffect(e)
                 end
             end",
            hand = c::LOCATION_HAND,
            ignition = c::EFFECT_TYPE_IGNITION,
        );
        let (log, _) = original_run(&[(SPELL, Location::HAND, 0)], "", &spell, &[]);
        assert!(!of_kinds(&log, &[c::MSG_SELECT_IDLECMD]).is_empty());
        of_kinds(&log, &[c::MSG_EFFECTS_CLOSED]).len()
    };
    assert_eq!(closed(c::LOCATION_HAND), 1);
    assert_eq!(closed(c::LOCATION_GRAVE), 0);
}

/// The effects that wait for the End Phase come one at a time after its windows (md A46).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn waiting_effects_come_one_by_one_after_the_window() {
    use c::{
        MSG_CHAINING as CHAINING, MSG_PHASE_WAITING as WAITING, MSG_SELECT_CHAIN as WINDOW,
        MSG_SELECT_EFFECTYN as ASK,
    };
    const END: i32 = 7;
    let trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O;
    let must = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F;
    let script = format!(
        "local mz, phase = {mz}, {phase}
         effect(c0,{trigger},phase,mz,1,function(e) e:SetCountLimit(1) end)
         effect(c1,{trigger},phase,mz,2)
         effect(c2,{must},phase,mz,3)
         effect(c3,{trigger},phase,mz,4)
         effect(c0,{quick},{free},mz,5,function(e) e:SetCountLimit(1) end)
         Duel.MdPhaseOrder({end_phase},'12,10,11,10')",
        mz = c::LOCATION_MZONE,
        phase = c::EVENT_PHASE | c::PHASE_END,
        end_phase = c::PHASE_END,
        quick = c::EFFECT_TYPE_QUICK_O,
        free = c::EVENT_FREE_CHAIN,
    );
    let cards = [
        (11, Location::MZONE, 0),
        (13, Location::MZONE, 1),
        (10, Location::MZONE, 2),
        (12, Location::MZONE, 3),
    ];
    let end_phase = |answers: &[i32]| {
        let (log, mut d) = original_run(&cards, &script, "", answers);
        let from = log
            .iter()
            .position(|f| u64::from(f[0]) == c::MSG_NEW_PHASE && f[1..3] == [0, 2])
            .unwrap();
        let log = log[from..].to_vec();
        let asked: Vec<u8> = (log.iter())
            .filter(|f| u64::from(f[0]) == ASK)
            .map(|f| f[2])
            .collect();
        let used = d.script_global_integer("used").unwrap();
        (
            of_kinds(&log, &[CHAINING, WAITING, WINDOW, ASK]),
            asked,
            used,
        )
    };
    // (the first answer passes the window of the move to the End Phase)
    // The window has the fast effect only; then the listed cards in order: 12 (no), 10 (must), the window again
    // (passed), 11 (yes), the window, and 13 (no), which the list does not name.
    let (order, asked, used) = end_phase(&[-1, -1, END, -1, 0, -1, -1, -1, 1, -1, -1, -1, 0]);
    assert_eq!(asked, [12, 11, 13]);
    assert_eq!(used, 31);
    assert_eq!(order[..4], [WAITING, WINDOW, ASK, CHAINING]);
}

/// An optional effect of the End Phase that the discard down to 6 cards makes usable is not offered any more.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_discard_to_the_hand_limit_opens_no_effect_of_the_end_phase() {
    let mut cards = vec![(10, Location::MZONE, 0)];
    // with the 5 cards of the start: 7
    cards.extend((0..2).map(|s| (20 + s, Location::HAND, s)));
    for (most, want) in [(7, 1), (6, 0)] {
        let script = format!(
            "effect(c0,{},{},{},1,function(e)
                 e:SetCondition(function() return Duel.GetFieldGroupCount(0,{},0)<={most} end)
             end)
             Duel.MdPhaseOrder({},'10')",
            c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            c::EVENT_PHASE | c::PHASE_END,
            c::LOCATION_MZONE,
            c::LOCATION_HAND,
            c::PHASE_END,
        );
        let answers: &[i32] = if most == 7 {
            &[7, 0, FIRST_CARD]
        } else {
            &[7, FIRST_CARD]
        };
        let (log, _) = original_run(&cards, &script, "", answers);
        let asked = [c::MSG_SELECT_EFFECTYN, c::MSG_SELECT_CARD];
        assert_eq!(of_kinds(&log, &asked).len(), want + 1);
    }
}

/// A no to a waiting effect of some cards in the GY counts for every copy there, not for the one on the field (md A60).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_no_to_a_waiting_effect_can_count_for_every_copy() {
    const END: i32 = 7;
    let trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O;
    let cards = [
        (10, Location::GRAVE, 0),
        (10, Location::GRAVE, 1),
        (11, Location::GRAVE, 2),
        (11, Location::GRAVE, 3),
        (10, Location::MZONE, 0),
    ];
    let asked = |listed: &str| {
        let script = format!(
            "local gy, mz, phase = {gy}, {mz}, {phase}
             effect(c0,{trigger},phase,gy,1)
             effect(c1,{trigger},phase,gy,2)
             effect(c2,{trigger},phase,gy,3)
             effect(c3,{trigger},phase,gy,4)
             effect(c4,{trigger},phase,mz,5)
             {listed}",
            gy = c::LOCATION_GRAVE,
            mz = c::LOCATION_MZONE,
            phase = c::EVENT_PHASE | c::PHASE_END,
        );
        let mut answers = vec![-1, -1, END, -1, -1];
        answers.extend([0; 5]);
        let (log, _) = original_run(&cards, &script, "", &answers);
        let end = log
            .iter()
            .position(|f| u64::from(f[0]) == c::MSG_NEW_PHASE && f[1..3] == [0, 2])
            .unwrap();
        (log[end..].iter())
            .filter(|f| u64::from(f[0]) == c::MSG_SELECT_EFFECTYN)
            .map(|f| f[2])
            .collect::<Vec<_>>()
    };
    assert_eq!(asked(""), [10, 10, 10, 11, 11]);
    assert_eq!(asked("Duel.MdDeclinedByCard('10,12')"), [10, 10, 11, 11]);
}

/// An Xyz Monster's position and zone are asked while its materials are on the field (md A47).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_xyz_monster_is_placed_before_its_materials_are_attached() {
    use c::{MSG_MOVE as MOVE, MSG_SELECT_PLACE as PLACE, MSG_SELECT_POSITION as POSITION};
    let run = |kind: u32| {
        let script = format!(
            "local e = Effect.CreateEffect(c0); e:SetType({field}); e:SetCode({proc})
             e:SetRange({hand}); e:SetValue({kind})
             e:SetTarget(function() e:SetLabelObject(c1) return true end)
             e:SetOperation(function() Duel.Overlay(c0, c1) end)
             c0:RegisterEffect(e)",
            field = c::EFFECT_TYPE_FIELD,
            proc = c::EFFECT_SPSUMMON_PROC,
            hand = c::LOCATION_HAND,
        );
        let cards = [(10, Location::HAND, 0), (11, Location::MZONE, 0)];
        // the Special Summon, then face-up Defense
        let (log, d) = original_run(&cards, &script, "", &[1, c::POS_FACEUP_DEFENSE as i32]);
        assert_eq!(u64::from(d.cards[0].position), c::POS_FACEUP_DEFENSE);
        // the material's zone
        assert_eq!(d.cards[0].sequence, 0);
        of_kinds(&log, &[MOVE, POSITION, PLACE])
    };
    assert_eq!(run(0x4900_0000), [POSITION, PLACE, MOVE, MOVE]);
    assert_eq!(run(0x4000_0000), [MOVE, POSITION, PLACE, MOVE]);
}

/// The ways to Normal Summon are asked with the card each belongs to, a single one too, and can be declined; an extra
/// Normal Summon is used before the ordinary one without a question (md A50).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_way_to_normal_summon_is_asked_and_the_count_is_not() {
    use c::{MSG_SELECT_IDLECMD as IDLE, MSG_SELECT_OPTION as OPTION, MSG_SUMMON_WAYS as WAYS};
    let way = |code: u64| {
        let kind = c::EFFECT_TYPE_SINGLE;
        format!(
            "local e = Effect.CreateEffect(c0); e:SetType({kind}); e:SetCode({code}); e:SetDescription(77)
             c0:RegisterEffect(e)"
        )
    };
    let proc = way(c::EFFECT_SUMMON_PROC);
    let only = way(c::EFFECT_LIMIT_SUMMON_PROC);
    let extra = format!(
        "local e = Effect.CreateEffect(c1); e:SetType({}); e:SetCode({}); e:SetRange({})
         e:SetTargetRange({},0); c1:RegisterEffect(e)",
        c::EFFECT_TYPE_FIELD,
        c::EFFECT_EXTRA_SUMMON_COUNT,
        c::LOCATION_MZONE,
        c::LOCATION_HAND,
    );
    let cards = [(10, Location::HAND, 0), (11, Location::MZONE, 3)];
    let run = |script: &str, answers: &[i32]| {
        let (log, d) = original_run(&cards, script, "", answers);
        let ways: Vec<Vec<u8>> = (log.iter())
            .filter(|f| u64::from(f[0]) == WAYS)
            .map(|f| f[1..].to_vec())
            .collect();
        let used = d.core.summoning.summon_count[0];
        let kinds = of_kinds(&log, &[IDLE, OPTION, WAYS]);
        (kinds, ways, d.cards[0].location, used)
    };
    let (mzone, hand) = (c::LOCATION_MZONE as u8, c::LOCATION_HAND as u8);
    let (kinds, ways, at, used) = run(&proc, &[0, 1]);
    assert_eq!(kinds[..3], [IDLE, WAYS, OPTION]);
    assert_eq!(ways[0], [0, 0, 1, 10, 0, 0, 0, 2, 0, 0, 0, 0, 10, 0, 0, 0]);
    assert_eq!((at, used), (mzone, 1));
    // the only way, declined
    let (kinds, ways, at, used) = run(&only, &[0, c::ASK_BACK]);
    assert_eq!(kinds[..4], [IDLE, WAYS, OPTION, IDLE]);
    assert_eq!(ways[0][7..], [1, 10, 0, 0, 0]);
    assert_eq!((at, used), (hand, 0));
    let (kinds, _, at, used) = run(&extra, &[0]);
    assert!(!kinds.contains(&OPTION));
    assert_eq!((at, used), (mzone, 0));
}

/// md A51: `Duel.MdLook` shows the cards and waits for the player.
#[test]
fn a_look_at_cards_waits_for_the_player() {
    use c::{MSG_CONFIRM_CARDS as CONFIRM, MSG_SELECT_LOOK as LOOK, MSG_SELECT_YESNO as YESNO};
    let kind = c::EFFECT_TYPE_IGNITION;
    let script = format!(
        "effect(c0, {kind}, 0, {}, 7, function(e)
             e:SetOperation(function(e, tp)
                 Duel.MdLook(tp, Duel.GetDecktopGroup(tp, 3))
                 Duel.MdLook(tp, Group.CreateGroup())
                 Duel.SelectYesNo(tp, 1)
             end)
         end)",
        c::LOCATION_MZONE
    );
    let (log, _) = original_run(&[(10, Location::MZONE, 0)], &script, "", &[5, 0, 0, 1]);
    assert_eq!(
        of_kinds(&log, &[CONFIRM, LOOK, YESNO])[..3],
        [CONFIRM, LOOK, YESNO]
    );
    let frame = |kind: u64| log.iter().find(|f| u64::from(f[0]) == kind).unwrap()[1..].to_vec();
    assert_eq!(frame(LOOK), frame(CONFIRM));
}

/// A Tribute Summon says how many Tributes it takes before they are picked, with a full board too, where the pick is a
/// `MSG_SELECT_UNSELECT_CARD` (md A52).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_tribute_summon_says_how_many_tributes() {
    use c::{
        MSG_SELECT_IDLECMD as IDLE, MSG_SELECT_TRIBUTE as PICK, MSG_SELECT_UNSELECT_CARD as FULL,
        MSG_TRIBUTES as SAYS,
    };
    for (level, monsters, count, pick) in [
        (4, 3, 0, 0),
        (5, 3, 1, PICK),
        (7, 3, 2, PICK),
        (5, 5, 1, FULL),
    ] {
        let script = format!(
            "local e = Effect.CreateEffect(c0); e:SetType({}); e:SetCode({}); e:SetValue({level})
             c0:RegisterEffect(e)",
            c::EFFECT_TYPE_SINGLE,
            c::EFFECT_CHANGE_LEVEL
        );
        let mut cards = vec![(10, Location::HAND, 0)];
        cards.extend((0..monsters).map(|i| (11 + i, Location::MZONE, i)));
        let (log, _) = original_run(&cards, &script, "", &[0]);
        let kinds = of_kinds(&log, &[IDLE, PICK, FULL, SAYS]);
        let says = log.iter().find(|f| u64::from(f[0]) == SAYS);
        if count == 0 {
            assert!(says.is_none(), "{kinds:?}");
            continue;
        }
        assert_eq!(kinds[..3], [IDLE, SAYS, pick], "level {level}");
        assert_eq!(says.unwrap()[1..], [0, count, 1]);
    }
}

/// A monster with two Special Summon procedures that can both be used is listed once, and the player then chooses
/// between the two (md A53).
#[test]
fn a_monster_with_two_procedures_is_listed_once() {
    let proc = format!(
        "local e = Effect.CreateEffect(c0); e:SetType({}); e:SetCode({}); e:SetRange({});
         c0:RegisterEffect(e); local e2 = e:Clone(); c0:RegisterEffect(e2)",
        c::EFFECT_TYPE_FIELD,
        c::EFFECT_SPSUMMON_PROC,
        c::LOCATION_HAND
    );
    let (log, _) = original_run(&[(10, Location::HAND, 0)], &proc, "", &[1]);
    let idle = (log
        .iter()
        .find(|f| u64::from(f[0]) == c::MSG_SELECT_IDLECMD))
    .unwrap();
    let summons = u32::from_le_bytes(idle[2..6].try_into().unwrap()) as usize;
    let at = 6 + 10 * summons;
    assert_eq!(idle[at..at + 4], 1u32.to_le_bytes());
    let options = log.iter().find(|f| u64::from(f[0]) == c::MSG_SELECT_OPTION);
    assert_eq!(options.unwrap()[2], 2);
}

/// A hand effect that two events of one window trigger is offered once (md A54).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_hand_effect_triggered_twice_is_offered_once() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function(e, tp, eg, ep, ev, re, r, rp)
             Duel.RaiseEvent(c0, 0x10000007, e, 0, tp, tp, 0)
             Duel.RaiseEvent(c0, 0x10000007, e, 0, tp, tp, 0)
         end)
         c0:RegisterEffect(a)
         local b = Effect.CreateEffect(c1); b:SetType({}); b:SetCode(0x10000007)
         b:SetProperty(0x10000); b:SetRange({}); c1:RegisterEffect(b)",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        c::LOCATION_HAND
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::HAND, 0)];
    let (log, _) = original_run(&cards, &script, "", &[5]);
    let sizes: Vec<u8> = (log.iter())
        .filter(|f| u64::from(f[0]) == c::MSG_SELECT_CHAIN)
        .map(|f| f[12])
        .collect();
    assert!(sizes.contains(&1) && !sizes.contains(&2), "{sizes:?}");
}

/// Triggers of two events of one window are listed in the order the events happened, not in the order their effects were
/// registered (md A55).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn waiting_triggers_are_listed_in_the_order_they_were_raised() {
    for (first, second, listed) in [(7, 8, [11, 12]), (8, 7, [12, 11])] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({zone})
             a:SetOperation(function(e, tp, eg, ep, ev, re, r, rp)
                 Duel.RaiseEvent(c0, 0x10000000 + {first}, e, 0, tp, tp, 0)
                 Duel.RaiseEvent(c0, 0x10000000 + {second}, e, 0, tp, tp, 0)
             end)
             c0:RegisterEffect(a)
             for i, card in ipairs({{c1, c2}}) do
                 local b = Effect.CreateEffect(card); b:SetType({}); b:SetCode(0x10000006 + i)
                 b:SetProperty(0x10000); b:SetRange({zone}); card:RegisterEffect(b)
             end",
            c::EFFECT_TYPE_IGNITION,
            c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            zone = c::LOCATION_MZONE,
        );
        let cards = [0, 1, 2].map(|i| (10 + i, Location::MZONE, i));
        let (log, _) = original_run(&cards, &script, "", &[5]);
        let window = (log.iter())
            .find(|f| u64::from(f[0]) == c::MSG_SELECT_CHAIN && f[12] == 2)
            .expect("both triggers in one window");
        let size = (window.len() - 16) / 2;
        let codes =
            [0, 1].map(|i| u32::from_le_bytes(window[16 + i * size..][..4].try_into().unwrap()));
        assert_eq!(codes, listed);
    }
}

/// A trigger of `Duel.MdWindowTriggers` has no question of its own: it is offered with the fast effects, in answer to
/// the other triggers too. One in the hand as well (md A68).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_window_trigger_is_offered_with_the_fast_effects() {
    let run = |listed: &str| {
        let granted = listed == "granted";
        let script = format!(
            "if {granted} then
                 local own = effect
                 function effect(card, kind, code, range, number, more)
                     if card ~= c2 then return own(card, kind, code, range, number, more) end
                     local e = Effect.CreateEffect(c0); e:SetType(kind); e:SetCode(code); e:SetRange(range)
                     more(e)
                     local g = Effect.CreateEffect(c0); g:SetType({grant}); g:SetRange(range)
                     g:SetTargetRange(range, 0); g:SetTarget(function(_, x) return x == c2 end)
                     g:SetLabelObject(e); c0:RegisterEffect(g)
                 end
             end
             local a = Effect.CreateEffect(c0); a:SetType({ignition}); a:SetRange({zone})
             a:SetOperation(function(e, tp) Duel.RaiseEvent(c0, 0x10000007, e, 0, tp, tp, 0) end)
             c0:RegisterEffect(a)
             for i, card in ipairs({{c1, c2}}) do
                 effect(card, {trigger}, 0x10000007, {zone}, i, function(e) e:SetProperty(0x10000) end)
             end
             Duel.MdWindowTriggers('{}')",
            if granted { "12" } else { listed },
            grant = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_GRANT,
            ignition = c::EFFECT_TYPE_IGNITION,
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            zone = c::LOCATION_MZONE,
        );
        let cards = [0, 1, 2].map(|i| (10 + i, Location::MZONE, i));
        let (log, _) = original_run(&cards, &script, "", &[5, 1, 0]);
        (log.iter())
            .filter_map(|f| match u64::from(f[0]) {
                c::MSG_SELECT_EFFECTYN => Some(("asked", f[2])),
                c::MSG_SELECT_CHAIN if f[12] > 0 => {
                    let kind = if f[2] == 0x7f { "triggers" } else { "window" };
                    Some((kind, f[12]))
                }
                c::MSG_CHAINING => Some(("link", f[1])),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run("")[1], ("triggers", 2));
    let apart = [
        ("link", 10),
        ("asked", 11),
        ("link", 11),
        ("window", 1),
        ("link", 12),
    ];
    assert_eq!(run("12"), apart);
    assert_eq!(run("12:268435463"), apart);
    assert_eq!(run("12:5")[1], ("triggers", 2));
    // an effect another card gives it is not the card's own
    assert_eq!(run("granted")[1], ("triggers", 2));
}

/// The player of an effect that switches control picks both zones, the one on his side first (md A69).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn one_player_picks_both_zones_of_a_switch_of_control() {
    for (first, second) in [("c0", "c1"), ("c1", "c0")] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({zone}); a:SetCountLimit(1)
             a:SetOperation(function(e, tp)
                 if c1:IsControler(tp) then Duel.GetControl(c1, 1 - tp) end
                 Duel.SwapControl({first}, {second})
             end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_IGNITION,
            zone = c::LOCATION_MZONE,
        );
        let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
        let (log, d) = original_run(&cards, &script, "", &[5]);
        let asked: Vec<(u8, u32)> = (log.iter())
            .filter(|f| u64::from(f[0]) == c::MSG_SELECT_PLACE)
            .map(|f| (f[1], u32::from_le_bytes(f[3..7].try_into().unwrap())))
            .collect();
        let n = asked.len();
        assert!(asked[n - 2..].iter().all(|a| a.0 == 0), "{asked:?}");
        assert_eq!(asked[n - 2].1 | 0x1f, !0, "{asked:x?}");
        assert_eq!(asked[n - 1].1 | 0x1f << 16, !0, "{asked:x?}");
        assert_eq!(d.cards[0].controller, Some(Player::Two));
        assert_eq!(d.cards[1].controller, Some(Player::One));
    }
}

/// A Continuous Trap that was to Special Summon itself and could not goes to the GY (md A71).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trap_monster_that_is_not_summoned_goes_to_the_gy() {
    for (summons, place) in [(true, Location::GRAVE), (false, Location::SZONE)] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetCode({})
             a:SetTarget(function(e, tp, eg, ep, ev, re, r, rp, chk)
                 if chk == 0 then return true end
                 if {summons} then Duel.SetOperationInfo(0, {}, c0, 1, tp, 0) end
             end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_ACTIVATE,
            c::EVENT_FREE_CHAIN,
            crate::chain::CATEGORY_SPECIAL_SUMMON,
        );
        let cards = [(LASTING_TRAP, Location::SZONE, 0)];
        let (_, d) = original_run(&cards, &script, "", &[0]);
        assert_eq!(d.cards[0].location, place.bits() as u8, "{summons}");
    }
}

/// A hint for the player (code 0) may carry `EFFECT_FLAG_SINGLE_RANGE`, which says nothing there.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_hint_effect_may_carry_the_single_range_flag() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function()
             local b = Effect.CreateEffect(c0); b:SetType({}); b:SetProperty({})
             b:SetDescription(1); b:SetReset({}); c0:RegisterEffect(b)
             Duel.SendtoGrave(c0, {})
         end)
         c0:RegisterEffect(a)",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_TYPE_SINGLE,
        crate::chain::eflag::SINGLE_RANGE | 0x0400_0000, // EFFECT_FLAG_CLIENT_HINT
        0x1fe_1000,
        c::REASON_EFFECT,
    );
    let (_, d) = original_run(&[(10, Location::MZONE, 0)], &script, "", &[5]);
    assert_eq!(d.cards[0].location, Location::GRAVE.bits() as u8);
}

/// Cards moved together raise their events in the order they moved, not in the order they were created (md A56).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn cards_sent_together_trigger_in_the_order_they_moved() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function() Duel.SendtoGrave(Group.FromCards(c1, c2), {}) end)
         c0:RegisterEffect(a)
         for _, card in ipairs({{c1, c2}}) do
             local b = Effect.CreateEffect(card); b:SetType({}); b:SetCode({})
             b:SetProperty(0x10000); card:RegisterEffect(b)
         end",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::REASON_EFFECT,
        c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_TO_GRAVE,
    );
    let cards = [(10, 0), (11, 2), (12, 1)].map(|(code, seq)| (code, Location::MZONE, seq));
    let (log, _) = original_run(&cards, &script, "", &[5]);
    let window = (log.iter())
        .find(|f| u64::from(f[0]) == c::MSG_SELECT_CHAIN && f[12] == 2)
        .expect("both triggers in one window");
    let size = (window.len() - 16) / 2;
    let codes =
        [0, 1].map(|i| u32::from_le_bytes(window[16 + i * size..][..4].try_into().unwrap()));
    assert_eq!(codes, [12, 11]);
}

/// Cards that are sent together: those on the field first, by their zones, then the others in the order they were picked
/// (md A57).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_field_is_sent_first_and_then_the_picks() {
    for (first, second, want) in [
        ("c1", "c2", [11, 12]),
        ("c2", "c1", [11, 12]),
        ("c2", "c3", [12, 13]),
        ("c3", "c2", [13, 12]),
        ("c0", "c1", [10, 11]),
        ("c1", "c0", [10, 11]),
    ] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
             a:SetOperation(function(e, tp)
                 local g = Group.FromCards({first}):Select(tp, 1, 1, nil)
                 g:Merge(Group.FromCards({second}):Select(tp, 1, 1, nil))
                 Duel.SendtoGrave(g, {})
             end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
            c::REASON_EFFECT,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::HAND, 0),
            (13, Location::HAND, 1),
        ];
        let (_, d) = original_run(&cards, &script, "", &[5, FIRST_CARD, FIRST_CARD]);
        let grave: Vec<u32> = (d.field.players[0].grave.iter())
            .map(|id| d.cards[id.0 as usize].data.code)
            .collect();
        assert_eq!(grave, want);
    }
}

/// The used cards of a chain go to the Graveyard in the order their links resolved, not by their zones (md A58).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn used_cards_are_sent_in_the_order_they_resolved() {
    for (first, second, want) in [("c1", "c2", [11, 12]), ("c2", "c1", [12, 11])] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
             a:SetOperation(function() {first}:CancelToGrave(false); {second}:CancelToGrave(false) end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::SZONE, 0),
            (12, Location::SZONE, 1),
        ];
        let (_, d) = original_run(&cards, &script, "", &[5]);
        let grave: Vec<u32> = (d.field.players[0].grave.iter())
            .map(|id| d.cards[id.0 as usize].data.code)
            .collect();
        assert_eq!(grave, want);
    }
}

/// "Used as material" of a Summon by procedure happens in the order the materials were picked, though they go to the
/// Graveyard by their zones (md A59).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn procedure_materials_trigger_in_the_order_of_the_picks() {
    for (first, second, listed) in [("c1", "c2", [11, 12]), ("c2", "c1", [12, 11])] {
        let script = format!(
            "local p = Effect.CreateEffect(c0); p:SetType({}); p:SetCode({}); p:SetRange({})
             p:SetProperty(0x40000)
             p:SetOperation(function(e, tp, eg, ep, ev, re, r, rp, c)
                 local g = Group.FromCards({first}):Select(tp, 1, 1, nil)
                 g:Merge(Group.FromCards({second}):Select(tp, 1, 1, nil))
                 c:SetMaterial(g); Duel.SendtoGrave(g, {})
             end)
             c0:RegisterEffect(p)
             for _, card in ipairs({{c1, c2}}) do
                 local b = Effect.CreateEffect(card); b:SetType({}); b:SetCode({})
                 b:SetProperty(0x10000); card:RegisterEffect(b)
             end",
            c::EFFECT_TYPE_FIELD,
            c::EFFECT_SPSUMMON_PROC,
            c::LOCATION_HAND,
            c::REASON_MATERIAL,
            c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_O,
            c::EVENT_BE_MATERIAL,
        );
        let cards = [
            (10, Location::HAND, 0),
            (11, Location::MZONE, 0),
            (12, Location::MZONE, 1),
        ];
        // the Special Summon, its two materials, and its position
        let (log, d) = original_run(&cards, &script, "", &[1, FIRST_CARD, FIRST_CARD, 1]);
        let grave: Vec<u32> = (d.field.players[0].grave.iter())
            .map(|id| d.cards[id.0 as usize].data.code)
            .collect();
        assert_eq!(grave, [11, 12]);
        let window = (log.iter())
            .find(|f| u64::from(f[0]) == c::MSG_SELECT_CHAIN && f[12] == 2)
            .expect("both triggers in one window");
        let size = (window.len() - 16) / 2;
        let codes =
            [0, 1].map(|i| u32::from_le_bytes(window[16 + i * size..][..4].try_into().unwrap()));
        assert_eq!(codes, listed);
    }
}

/// A monster a material or an equipped card gives an effect to is named with the prompt, whether or not that effect can
/// be used now (md A61).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_with_a_lent_effect_is_named() {
    let lent = |script: &str| {
        let script = format!(
            "local own = {ignition}
             effect(c0,own,0,{mz},1)
             local e = Effect.GlobalEffect(); e:SetType({startup}); e:SetCode({code})
             e:SetOperation(function() {script} end)
             Duel.RegisterEffect(e, 0)",
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            startup = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            code = c::EVENT_STARTUP,
        );
        let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
        let (log, _) = original_run(&cards, &script, "", &[]);
        (log.iter().find(|f| u64::from(f[0]) == c::MSG_LENT_EFFECTS)).map(|f| f[1..].to_vec())
    };
    let material = |condition: &str| {
        format!(
            "effect(c1,{kind},0,{mz},2,function(e)
                 e:SetCondition(function() return {condition} end)
                 e:SetTarget(function(_,_,_,_,_,_,_,_,chk) return chk~=0 end)
             end)
             Duel.Overlay(c0,c1)",
            kind = c::EFFECT_TYPE_XMATERIAL | c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
        )
    };
    let named = Some(vec![1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(lent(""), None);
    assert_eq!(lent(&material("true")), named);
    assert_eq!(lent(&material("false")), None);
    let equipped = format!(
        "local given = Effect.CreateEffect(c1)
         given:SetType(own); given:SetRange({mz}); given:SetDescription(2)
         given:SetTarget(function(_,_,_,_,_,_,_,_,chk) return chk~=0 end)
         local grant = Effect.CreateEffect(c1)
         grant:SetType({grant}); grant:SetRange({sz}); grant:SetTargetRange({mz},0)
         grant:SetTarget(function(e,c) return e:GetHandler():GetEquipTarget()==c end)
         grant:SetLabelObject(given)
         c1:RegisterEffect(grant)
         Duel.Equip(0,c1,c0)
         local limit = Effect.CreateEffect(c1)
         limit:SetType({single}); limit:SetCode({limit}); limit:SetValue(1)
         c1:RegisterEffect(limit)",
        single = c::EFFECT_TYPE_SINGLE,
        limit = c::EFFECT_EQUIP_LIMIT,
        grant = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_GRANT,
        mz = c::LOCATION_MZONE,
        sz = c::LOCATION_SZONE,
    );
    assert_eq!(lent(&equipped), named);
}

/// Detaching by an effect asks for the monster of each material first, then for the material; an open number can stop
/// at a monster once it is enough, and the cost of an activation can go back to the monster (md A62).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_material_is_detached_from_a_chosen_monster() {
    // `cancelable, max, cards` of each pick, and the materials left
    let run = |cost: bool, min: u32, max: u32, picks: usize| {
        let detach = format!(
            "Duel.RemoveOverlayCard(0,1,0,{min},{max},{})",
            if cost {
                c::REASON_COST
            } else {
                c::REASON_EFFECT
            }
        );
        let set = if cost {
            format!("e:SetCost(function(_,_,_,_,_,_,_,_,chk) if chk==0 then return true end {detach} end)")
        } else {
            format!("e:SetOperation(function() {detach} end)")
        };
        let script = format!(
            "effect(c0,{kind},0,{mz},1,function(e) {set} end)
             local e = Effect.GlobalEffect(); e:SetType({startup}); e:SetCode({code})
             e:SetOperation(function() Duel.Overlay(c0,c2) Duel.Overlay(c0,c3) Duel.Overlay(c1,c4) end)
             Duel.RegisterEffect(e, 0)",
            startup = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            code = c::EVENT_STARTUP,
            kind = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::HAND, 0),
            (13, Location::HAND, 1),
            (14, Location::HAND, 2),
        ];
        let mut answers = vec![5];
        answers.extend(vec![FIRST_CARD; picks]);
        let (log, d) = original_run(&cards, &script, "", &answers);
        let asked: Vec<(u8, u8, u8)> = (log.iter())
            .filter(|f| u64::from(f[0]) == c::MSG_SELECT_CARD)
            .map(|f| (f[2], f[7], f[11]))
            .collect();
        let left: Vec<usize> = (d.cards[..2].iter())
            .map(|x| x.xyz_materials.len())
            .collect();
        (asked, left)
    };
    let two = vec![(0, 1, 2), (0, 1, 2), (0, 1, 2), (0, 1, 1)];
    assert_eq!(run(false, 2, 2, 4), (two, vec![0, 1]));
    let open = vec![(0, 1, 2), (0, 2, 2), (1, 1, 2)];
    assert_eq!(run(false, 1, 3, 2), (open, vec![2, 1]));
    let cost = vec![(0, 1, 2), (1, 1, 2)];
    assert_eq!(run(true, 1, 1, 2), (cost, vec![1, 1]));
}

/// Monsters Summoned together get their zones in the order the player picked them in (md A63).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_picked_group_is_summoned_in_the_order_of_the_picks() {
    for (first, second, want) in [("c1", "c2", 11), ("c2", "c1", 12)] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
             a:SetOperation(function(e, tp)
                 local g = Group.FromCards({first}):Select(tp, 1, 1, nil)
                 g:Merge(Group.FromCards({second}):Select(tp, 1, 1, nil))
                 Duel.SpecialSummon(g, 0, tp, tp, true, true, {})
             end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
            c::POS_FACEUP_ATTACK,
        );
        let cards = [
            (10, Location::MZONE, 1),
            (11, Location::HAND, 0),
            (12, Location::HAND, 1),
        ];
        let (log, _) = original_run(&cards, &script, "", &[5, FIRST_CARD, FIRST_CARD]);
        let moved = (log.iter())
            .find(|f| u64::from(f[0]) == c::MSG_MOVE)
            .unwrap();
        assert_eq!(moved[1], want);
    }
}

/// An optional effect of a card the original does not list for the phase is offered in the window, that of a card the
/// original does not have waits (md A64).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_the_original_does_not_list_for_a_phase_is_in_the_window() {
    const END: i32 = 7;
    let trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O;
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::MZONE, 2),
    ];
    let run = |foreign: &str, answers: &[i32]| {
        let script = format!(
            "local mz, phase = {mz}, {phase}
             effect(c0,{trigger},phase,mz,1)
             effect(c1,{trigger},phase,mz,2)
             effect(c2,{trigger},phase,mz,3)
             Duel.MdPhaseOrder({end},'10')
             {foreign}",
            mz = c::LOCATION_MZONE,
            phase = c::EVENT_PHASE | c::PHASE_END,
            end = c::PHASE_END,
        );
        let (log, _) = original_run(&cards, &script, "", answers);
        let end = log
            .iter()
            .position(|f| u64::from(f[0]) == c::MSG_NEW_PHASE && f[1..3] == [0, 2])
            .unwrap();
        let (mut window, mut asked) = (Vec::new(), Vec::new());
        for f in &log[end..] {
            match u64::from(f[0]) {
                c::MSG_SELECT_CHAIN if f[12] > 0 => window.push(f[12]),
                c::MSG_SELECT_EFFECTYN => asked.push(f[2]),
                _ => {}
            }
        }
        (window, asked)
    };
    assert_eq!(run("", &[END, 0, 0, 0]), (vec![], vec![10, 11, 12]));
    assert_eq!(
        run("Duel.MdForeign('12')", &[END, -1, 0, 0]),
        (vec![1], vec![10, 12])
    );
    // cards that share a place go by zone
    let shared = format!(
        "Duel.MdForeign(''); Duel.MdPhaseOrder({},'12+11')",
        c::PHASE_END
    );
    assert_eq!(run(&shared, &[END, 0, 0, 0]), (vec![], vec![10, 11, 12]));
}

/// An effect in the hand "before you draw" is offered, also when no card outside it has one (md A81).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_in_the_hand_is_offered_before_the_draw() {
    let script = format!(
        "effect(c0,{},{},{},1)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_PREDRAW,
        c::LOCATION_HAND,
    );
    let (log, _) = original_run(&[(10, Location::HAND, 0)], &script, "", &[7]);
    let next = (log.iter())
        .rposition(|f| u64::from(f[0]) == c::MSG_NEW_PHASE)
        .unwrap();
    let kinds: Vec<u64> = log[next..].iter().map(|f| u64::from(f[0])).collect();
    assert!(kinds.contains(&c::MSG_SELECT_EFFECTYN), "{kinds:?}");
}

/// Cards placed face-down together are arranged by their player once the opponent saw them (md A83).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn cards_placed_face_down_together_are_arranged() {
    let run = |place: &str, picks: &[i32]| {
        let script = format!(
            "effect(c0,{},0,{},9,function(e)
                 e:SetOperation(function(e,tp) local g=Group.FromCards(c1,c2) {place} end)
             end)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::GRAVE, 0),
            (12, Location::GRAVE, 1),
        ];
        let (log, d) = original_run(&cards, &script, "", &[&[5], picks].concat());
        let arranged = (log.iter())
            .filter(|f| {
                u64::from(f[0]) == c::MSG_HINT && f[3..11] == c::HINT_MD_ARRANGE.to_le_bytes()
            })
            .count();
        let at = [1, 2].map(|i: usize| d.cards[i].sequence);
        (arranged, at[0] < at[1])
    };
    let summon = format!(
        "Duel.SpecialSummon(g,0,tp,tp,true,true,{})",
        c::POS_FACEDOWN_DEFENSE
    );
    let shown = format!("{summon} Duel.ConfirmCards(1-tp,g)");
    assert_eq!(run(&summon, &[]).0, 0);
    let (a, b) = (
        run(&shown, &[FIRST_CARD; 2]),
        run(&shown, &[SECOND_CARD, FIRST_CARD]),
    );
    assert_eq!((a.0, b.0), (2, 2));
    assert_ne!(a.1, b.1);
}

/// An effect "at the start of" a phase is asked about before the first window, and no more once declined (md A80).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_at_the_start_of_a_phase_comes_before_the_windows() {
    let script = format!(
        "local mz, phase, trigger = {mz}, {phase}, {trigger}
         effect(c0,trigger,phase,mz,1)
         effect(c1,trigger,phase,mz,2)
         Duel.MdForeign('')
         Duel.MdPhaseOrder({start},'10')",
        mz = c::LOCATION_MZONE,
        phase = c::EVENT_PHASE | c::PHASE_END,
        trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        start = 0x1_0000 | c::PHASE_END,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (log, _) = original_run(&cards, &script, "", &[7, 0, -1]);
    let asked: Vec<(u64, u8)> = (log.iter())
        .filter_map(|f| match u64::from(f[0]) {
            c::MSG_SELECT_CHAIN if f[12] > 0 => Some((c::MSG_SELECT_CHAIN, f[12])),
            c::MSG_SELECT_EFFECTYN => Some((c::MSG_SELECT_EFFECTYN, f[2])),
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [(c::MSG_SELECT_EFFECTYN, 10), (c::MSG_SELECT_CHAIN, 1)]
    );
}

/// "You can activate each of these effects once per turn": one used is offered again, one declined is not (md A46).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_used_in_a_phase_is_offered_again() {
    let script = format!(
        "effect(c0, {}, {}, {}, 1)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_PHASE | c::PHASE_END,
        c::LOCATION_MZONE,
    );
    let (log, _) = original_run(&[(10, Location::MZONE, 0)], &script, "", &[7, 1, 1, 0]);
    let asked = (log.iter()).filter(|f| u64::from(f[0]) == c::MSG_SELECT_EFFECTYN);
    assert_eq!(asked.count(), 3);
}

/// A trigger about a monster that an attack flips waits until after damage calculation, also on another card (md A73).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trigger_about_a_flipped_attack_target_waits_for_the_damage() {
    // The flip itself, and the same flip as a change of position (md A92, Konami Q&A 21390)
    for event in [c::EVENT_FLIP, c::EVENT_CHANGE_POS] {
        flipped_attack_target(event);
    }
}

fn flipped_attack_target(event: u64) {
    let card = |owner, code, location, sequence, position| NewCard {
        team: owner,
        duelist: 0,
        controller: owner,
        code,
        location,
        sequence,
        position,
    };
    let (one, two) = (Player::One, Player::Two);
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
        .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 2, Location::MZONE, 0, Position::FACEDOWN_DEFENSE))
        .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
    for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
        b = b.card(card(
            player,
            3,
            Location::DECK,
            s,
            Position::FACEDOWN_DEFENSE,
        ));
    }
    let mut d = b.build().unwrap();
    let h = d.cards[2].lua.clone();
    d.lua_mut().set_global_object("c2", &h);
    let script = format!(
        "local e = Effect.CreateEffect(c2); e:SetType({}); e:SetCode({}); e:SetRange({})
         e:SetProperty(0x10000 | 0x4000); c2:RegisterEffect(e)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        event,
        c::LOCATION_GRAVE,
    );
    assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
    d.start();
    let mut log = Vec::new();
    for _ in 0..200 {
        let status = d.process();
        let mut last = 0;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = u64::from(f[0]);
            log.push(last);
        }
        if status == crate::Status::Awaiting {
            let answer: i32 = match last {
                c::MSG_SELECT_EFFECTYN => break,
                c::MSG_SELECT_CARD => {
                    d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                    continue;
                }
                c::MSG_SELECT_IDLECMD => 6,
                c::MSG_SELECT_BATTLECMD => 1,
                _ => -1,
            };
            d.respond(&answer.to_le_bytes());
        }
    }
    assert_eq!(log.last(), Some(&c::MSG_SELECT_EFFECTYN), "{:?}", d.error());
    assert!(log.contains(&c::MSG_BATTLE), "{log:?}");
}

/// An effect about being sent to the GY is not activated once the card has left the GY (md A86).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_about_being_sent_to_the_gy_needs_the_card_there() {
    for (flags, after, want) in [
        (0, "", 1),
        (c::DUEL_MD_CHAIN_EFFECT, "", 1),
        (
            c::DUEL_MD_CHAIN_EFFECT,
            "Duel.SpecialSummon(c0, 0, 0, 0, true, true, 1)",
            0,
        ),
        (0, "Duel.SpecialSummon(c0, 0, 0, 0, true, true, 1)", 1),
    ] {
        let script = format!(
            "local a = effect({}, {}); a:SetProperty(0x10000); a:SetOperation(count); c0:RegisterEffect(a)
             local b = Effect.CreateEffect(c1); b:SetType({}); b:SetRange({})
             b:SetOperation(function() Duel.SendtoGrave(c0, 0x40); {after} end)
             c1:RegisterEffect(b)",
            SINGLE | c::EFFECT_TYPE_TRIGGER_F,
            c::EVENT_TO_GRAVE,
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
        );
        let mut d = play_with(
            flags,
            1,
            Location::HAND,
            Position::FACEDOWN_DEFENSE,
            &script,
            &[5],
            0,
        );
        assert_eq!(ran(&mut d), want, "{flags:#x} {after}");
    }
}

/// An effect about the Summon of its own monster is not activated once the monster has left the field (md A78).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_about_its_own_summon_needs_the_monster_on_the_field() {
    for (flags, after, want) in [
        (0, "", 1),
        (c::DUEL_MD_CHAIN_EFFECT, "", 1),
        (c::DUEL_MD_CHAIN_EFFECT, "Duel.SendtoGrave(c0, 0x40)", 0),
        (0, "Duel.SendtoGrave(c0, 0x40)", 1),
    ] {
        let script = format!(
            "local a = effect({}, {}); a:SetProperty(0x10000); a:SetOperation(count); c0:RegisterEffect(a)
             local b = Effect.CreateEffect(c1); b:SetType({}); b:SetRange({})
             b:SetOperation(function() Duel.SpecialSummon(c0, 0, 0, 0, true, true, 1); {after} end)
             c1:RegisterEffect(b)",
            SINGLE | c::EFFECT_TYPE_TRIGGER_F,
            c::EVENT_SPSUMMON_SUCCESS,
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
        );
        let mut d = play_with(
            flags,
            1,
            Location::HAND,
            Position::FACEDOWN_DEFENSE,
            &script,
            &[5],
            0,
        );
        assert_eq!(ran(&mut d), want, "{flags:#x} {after}");
    }
}

/// `Duel.MdReplayAttack()`: the player is asked whether to go on with the attack (md A77).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_can_replay_an_attack() {
    let card = |owner, code, location, sequence, position| NewCard {
        team: owner,
        duelist: 0,
        controller: owner,
        code,
        location,
        sequence,
        position,
    };
    let (one, two) = (Player::One, Player::Two);
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
        .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 2, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
    for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
        b = b.card(card(
            player,
            3,
            Location::DECK,
            s,
            Position::FACEDOWN_DEFENSE,
        ));
    }
    let mut d = b.build().unwrap();
    let h = d.cards[2].lua.clone();
    d.lua_mut().set_global_object("c2", &h);
    let script = format!(
        "local e = Effect.CreateEffect(c2); e:SetType({}); e:SetCode({}); e:SetRange({})
         e:SetCondition(function() return not done end)
         e:SetOperation(function() done=true; Duel.MdReplayAttack() end); c2:RegisterEffect(e)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F,
        c::EVENT_ATTACK_ANNOUNCE,
        c::LOCATION_GRAVE,
    );
    assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
    d.start();
    let mut log = Vec::new();
    for _ in 0..200 {
        let status = d.process();
        let mut last = 0;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = u64::from(f[0]);
            log.push(last);
        }
        if status == crate::Status::Awaiting {
            let answer: i32 = match last {
                c::MSG_SELECT_YESNO => break,
                c::MSG_SELECT_CARD => {
                    d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                    continue;
                }
                c::MSG_SELECT_IDLECMD => 6,
                c::MSG_SELECT_BATTLECMD => 1,
                _ => -1,
            };
            d.respond(&answer.to_le_bytes());
        }
    }
    assert_eq!(log.last(), Some(&c::MSG_SELECT_YESNO), "{:?}", d.error());
    assert!(!log.contains(&c::MSG_BATTLE), "{log:?}");
}

/// What lasts until the end of a battle's damage calculation ends with an attack that is stopped (md A86).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_stopped_attack_ends_what_lasts_for_that_battle() {
    let card = |owner, code, location, sequence, position| NewCard {
        team: owner,
        duelist: 0,
        controller: owner,
        code,
        location,
        sequence,
        position,
    };
    let (one, two) = (Player::One, Player::Two);
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
        .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 2, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
    for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
        b = b.card(card(
            player,
            3,
            Location::DECK,
            s,
            Position::FACEDOWN_DEFENSE,
        ));
    }
    let mut d = b.build().unwrap();
    let h = d.cards[2].lua.clone();
    d.lua_mut().set_global_object("c2", &h);
    let script = format!(
        "local e = Effect.CreateEffect(c2); e:SetType({}); e:SetCode({}); e:SetRange({})
         e:SetOperation(function()
           local a = Effect.CreateEffect(c2); a:SetType({}); a:SetCode({}); a:SetProperty({})
           a:SetTargetRange(0, 1); a:SetReset({}); Duel.RegisterEffect(a, 1)
           before = Duel.IsPlayerAffectedByEffect(0, {}) ~= nil
           Duel.NegateAttack() end)
         c2:RegisterEffect(e)
         function after() ran = before and Duel.IsPlayerAffectedByEffect(0, {}) == nil and 1 or 0 end",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F,
        c::EVENT_ATTACK_ANNOUNCE,
        c::LOCATION_GRAVE,
        c::EFFECT_TYPE_FIELD,
        c::EFFECT_AVOID_BATTLE_DAMAGE,
        0x800,
        c::RESET_PHASE | c::PHASE_DAMAGE_CAL,
        c::EFFECT_AVOID_BATTLE_DAMAGE,
        c::EFFECT_AVOID_BATTLE_DAMAGE,
    );
    assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
    d.start();
    let mut log = Vec::new();
    for _ in 0..200 {
        let status = d.process();
        let mut last = 0;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = u64::from(f[0]);
            log.push(last);
        }
        if status == crate::Status::Awaiting {
            let answer: i32 = match last {
                c::MSG_SELECT_BATTLECMD if log.contains(&c::MSG_ATTACK) => break,
                c::MSG_SELECT_CARD => {
                    d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                    continue;
                }
                c::MSG_SELECT_IDLECMD => 6,
                c::MSG_SELECT_BATTLECMD => 1,
                _ => -1,
            };
            d.respond(&answer.to_le_bytes());
        }
    }
    assert!(!log.contains(&c::MSG_BATTLE), "{log:?}");
    assert!(d.load_script("=after", b"after()"), "{:?}", d.error());
    assert_eq!(ran(&mut d), 1, "{:?}", d.error());
}

/// A quick effect may be keyed to `EVENT_BATTLE_CONFIRM` (G Golem Dignified Trilithon).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_quick_effect_can_wait_for_the_time_before_damage_calculation() {
    let card = |owner, code, location, sequence, position| NewCard {
        team: owner,
        duelist: 0,
        controller: owner,
        code,
        location,
        sequence,
        position,
    };
    let (one, two) = (Player::One, Player::Two);
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
        .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 2, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
    for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
        b = b.card(card(
            player,
            3,
            Location::DECK,
            s,
            Position::FACEDOWN_DEFENSE,
        ));
    }
    let mut d = b.build().unwrap();
    let h = d.cards[2].lua.clone();
    d.lua_mut().set_global_object("c2", &h);
    let script = format!(
        "local e = Effect.CreateEffect(c2); e:SetType({}); e:SetCode({}); e:SetRange({})
         e:SetCountLimit(1)
         e:SetOperation(function() end); c2:RegisterEffect(e)",
        c::EFFECT_TYPE_QUICK_O,
        c::EVENT_BATTLE_CONFIRM,
        c::LOCATION_GRAVE,
    );
    assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
    d.start();
    let mut log = Vec::new();
    for _ in 0..200 {
        let status = d.process();
        let mut last = 0;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = u64::from(f[0]);
            log.push(last);
        }
        if status == crate::Status::Awaiting {
            let answer: i32 = match last {
                c::MSG_SELECT_CHAIN => 0,
                c::MSG_SELECT_CARD => {
                    d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                    continue;
                }
                c::MSG_SELECT_IDLECMD => 6,
                c::MSG_SELECT_BATTLECMD => 1,
                _ => -1,
            };
            d.respond(&answer.to_le_bytes());
        }
    }
    let at = |m: u64| log.iter().position(|&l| l == m);
    let (chain, battle) = (at(c::MSG_CHAINING), at(c::MSG_BATTLE));
    assert!(chain.is_some() && chain < battle, "{log:?} {:?}", d.error());
}

/// The monsters of a Pendulum Summon get their zones in the order of the picks (md A72).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_pendulum_summon_places_the_monsters_in_the_order_of_the_picks() {
    for (first, second, want) in [("c1", "c2", [11, 12]), ("c2", "c1", [12, 11])] {
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetCode({}); a:SetRange({})
             a:SetProperty(0x40400)
             a:SetCondition(function() return true end)
             a:SetOperation(function(e, tp, eg, ep, ev, re, r, rp, c, sg)
                 sg:Merge(Group.FromCards({first}):Select(tp, 1, 1, nil))
                 sg:Merge(Group.FromCards({second}):Select(tp, 1, 1, nil))
             end)
             a:SetValue({})
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_FIELD,
            c::EFFECT_SPSUMMON_PROC_G,
            c::LOCATION_MZONE,
            0x4a00_0000,
        );
        let cards = [
            (10, Location::MZONE, 1),
            (11, Location::HAND, 0),
            (12, Location::HAND, 1),
        ];
        let (log, _) = original_run(&cards, &script, "", &[1, FIRST_CARD, FIRST_CARD, 1, 1]);
        let moved: Vec<u8> = (log.iter())
            .filter(|f| u64::from(f[0]) == c::MSG_MOVE)
            .map(|f| f[1])
            .collect();
        assert_eq!(moved[..2], want);
    }
}

/// A monster picked for an effect's Normal Summon can be changed at the question of its Tributes (md A65).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn no_tributes_goes_back_to_the_choice_of_the_monster() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function(e, tp)
             local g = Group.FromCards(c1, c2):Select(tp, 1, 1, nil)
             Duel.Summon(tp, g:GetFirst(), true, nil)
         end)
         c0:RegisterEffect(a)
         for _, card in ipairs({{c1, c2}}) do
             local e = Effect.CreateEffect(card); e:SetType({}); e:SetCode({}); e:SetValue(5)
             card:RegisterEffect(e)
         end",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_TYPE_SINGLE,
        c::EFFECT_CHANGE_LEVEL,
    );
    let cards = [
        (10, Location::MZONE, 1),
        (11, Location::HAND, 0),
        (12, Location::HAND, 1),
    ];
    let (log, _) = original_run(
        &cards,
        &script,
        "",
        &[5, FIRST_CARD, -1, FIRST_CARD, FIRST_CARD],
    );
    let kinds = [
        c::MSG_SELECT_CARD,
        c::MSG_SELECT_TRIBUTE,
        c::MSG_RETRY,
        c::MSG_SUMMONED,
    ];
    assert_eq!(
        of_kinds(&log, &kinds),
        [
            c::MSG_SELECT_CARD,
            c::MSG_SELECT_TRIBUTE,
            c::MSG_SELECT_CARD,
            c::MSG_SELECT_TRIBUTE,
            c::MSG_SUMMONED
        ]
    );
}

/// `Duel.MdSummonOrSet`: the monster is picked, then its position, and "no" to the Tributes of the Set goes back to the
/// pick (md A76).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_lets_a_monster_be_summoned_or_set() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function(e, tp) Duel.MdSummonOrSet(tp, Group.FromCards(c1, c2), true, nil) end)
         c0:RegisterEffect(a)
         for card, code in pairs({{[c1] = {}, [c2] = {}}}) do
             local e = Effect.CreateEffect(card); e:SetType({}); e:SetCode(code); e:SetValue(5)
             card:RegisterEffect(e)
         end",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_CHANGE_LEVEL,
        c::EFFECT_CANNOT_MSET,
        c::EFFECT_TYPE_SINGLE,
    );
    let cards = [
        (10, Location::MZONE, 1),
        (11, Location::HAND, 0),
        (12, Location::HAND, 1),
    ];
    let (down, up) = (c::POS_FACEDOWN_DEFENSE as i32, c::POS_FACEUP_ATTACK as i32);
    for (answers, last) in [
        (vec![5, FIRST_CARD, down, FIRST_CARD], c::MSG_SET),
        (vec![5, FIRST_CARD, up, FIRST_CARD], c::MSG_SUMMONED),
        (vec![5, FIRST_CARD, down, -1, SECOND_CARD], c::MSG_SUMMONED),
    ] {
        let (log, _) = original_run(&cards, &script, "", &answers);
        let kinds = [
            c::MSG_SELECT_POSITION,
            c::MSG_SELECT_CARD,
            c::MSG_RETRY,
            c::MSG_SET,
            c::MSG_SUMMONED,
        ];
        let mut want = vec![c::MSG_SELECT_CARD, c::MSG_SELECT_POSITION];
        want.extend((answers.len() == 5).then_some(c::MSG_SELECT_CARD));
        want.push(last);
        assert_eq!(of_kinds(&log, &kinds), want);
        let hints = (log.iter())
            .filter(|m| m.starts_with(&[c::MSG_HINT as u8, c::HINT_SELECTMSG as u8]))
            .map(|m| u64::from_le_bytes(m[3..11].try_into().unwrap()))
            .filter(|h| h >> 61 == 1)
            .collect::<Vec<_>>();
        let second = c::SUMMON_OR_SET | 1 << 32 | 2 << 16 | 1;
        assert_eq!(hints[..2], [c::SUMMON_OR_SET, second]);
    }
}

/// "You can only control 1 ...": with one face-up, another can only be Special Summoned face-down, and a Summon that
/// did not ask first fails.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_second_copy_of_a_unique_monster_cannot_be_special_summoned() {
    for (unique, want) in [
        ("one = false", 3),
        ("one = true; c1:SetUniqueOnField(1, 0, aux_any, 4)", 6),
    ] {
        let script = format!(
            "function aux_any() return true end
             {unique}
             local e = Effect.CreateEffect(c1); e:SetType({}); e:SetCode({}); e:SetRange({})
             e:SetOperation(function()
                 if c0:IsCanBeSpecialSummoned(e, 0, 0, false, false) then count() end
                 if c0:IsCanBeSpecialSummoned(e, 0, 0, false, false, {}) then count() count() end
                 if one and Duel.SpecialSummon(c0, 0, 0, 0, false, false, {}) == 0 then count() count() count() count() end
             end)
             c1:RegisterEffect(e)",
            c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            c::EVENT_PHASE_START | c::PHASE_MAIN1,
            c::LOCATION_MZONE,
            c::POS_FACEDOWN_DEFENSE,
            c::POS_FACEUP_ATTACK,
        );
        let down = Position::FACEDOWN_DEFENSE;
        let mut d = play(2, Location::HAND, down, &script, &[], 0);
        assert_eq!(ran(&mut d), want);
    }
}

/// The copy that was there first stays when the newcomer gets the name only on the field (Amazoness Baby Tiger, md A86).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_newcomer_that_takes_the_name_of_a_unique_monster_is_destroyed() {
    let script = format!(
        "named = false
         function same(c) return c == c1 or named end
         c1:SetUniqueOnField(1, 0, same, 4)
         local e = Effect.CreateEffect(c1); e:SetType({0}); e:SetCode({1}); e:SetRange({2})
         e:SetOperation(function()
             if not named and Duel.SpecialSummon(c0, 0, 0, 0, true, true, {3}) == 1 then named = true end
         end)
         c1:RegisterEffect(e)
         local f = Effect.CreateEffect(c1); f:SetType({0}); f:SetCode({4}); f:SetRange({2})
         f:SetOperation(function(_, _, eg) if eg:IsContains(c0) then count() else count() count() end end)
         c1:RegisterEffect(f)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        c::EVENT_PHASE_START | c::PHASE_MAIN1,
        c::LOCATION_MZONE,
        c::POS_FACEUP_ATTACK,
        c::EVENT_LEAVE_FIELD,
    );
    let down = Position::FACEDOWN_DEFENSE;
    let mut d = play(2, Location::HAND, down, &script, &[], 0);
    assert_eq!(ran(&mut d), 1, "{:?}", d.error());
}

/// A Token banished "until" some time is gone: it does not return to the field (md A79).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_banished_token_does_not_return_to_the_field() {
    let script = format!(
        "function startup()
             Duel.Remove(c0, 0, {})
             Duel.ReturnToField(c0)
         end",
        c::REASON_EFFECT | c::REASON_TEMPORARY
    );
    for (code, back) in [(1, true), (TOKEN, false)] {
        let d = play(
            code,
            Location::MZONE,
            Position::FACEUP_ATTACK,
            &script,
            &[],
            0,
        );
        let here = u64::from(d.cards[0].location) == c::LOCATION_MZONE;
        assert_eq!(here, back, "{:?}", d.error());
    }
}

/// Whether a card can be a material for no named monster: its value function gets nil for that monster, then the rest.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_that_is_not_there_is_nil_for_a_value() {
    let script = format!(
        "effect(c0,{},0,{},9,function(e)
             e:SetOperation(function(e,tp)
                 local e1=Effect.CreateEffect(c0)
                 e1:SetType({})
                 e1:SetCode({})
                 e1:SetValue(function(e,c,sumtype) seen = (c==nil and type(sumtype)=='number') and 1 or 2 return 0 end)
                 c0:RegisterEffect(e1)
                 c0:IsCanBeFusionMaterial()
             end)
         end)",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_TYPE_SINGLE,
        c::EFFECT_CANNOT_BE_FUSION_MATERIAL,
    );
    let (_, mut d) = original_run(&[(11, Location::MZONE, 0)], &script, "", &[5]);
    assert_eq!(d.script_global_integer("seen").unwrap(), 1);
}

/// "If this card leaves the field": not from the Deck, but from the GY or the hand; "returned to the Deck" does (md A84).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_back_in_the_deck_does_not_trigger() {
    for (to, code, want) in [
        ("Duel.SendtoGrave(c0", c::EVENT_LEAVE_FIELD, 1),
        ("Duel.SendtoHand(c0,nil", c::EVENT_LEAVE_FIELD, 1),
        ("Duel.SendtoDeck(c0,nil,0", c::EVENT_LEAVE_FIELD, 0),
        ("Duel.SendtoDeck(c0,nil,0", c::EVENT_TO_DECK, 1),
    ] {
        let script = format!(
            "ran=0
             effect(c0,{},0,{},9,function(e)
                 e:SetOperation(function(e,tp) {to},{}) end)
             end)
             effect(c0,{},{code},0,8,function(e)
                 e:SetOperation(function(e,tp) ran=1 end)
             end)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
            c::REASON_EFFECT,
            c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_F,
        );
        let (_, mut d) = original_run(&[(11, Location::MZONE, 0)], &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{to} {code}: {:?}", d.error());
    }
}

/// The order of a battle's damage (Konami Q&A 15393): an LP gain is decided before the damage becomes 0 (Muscle
/// Medic, Dark Flare Swordsman), and a condition on the damage reads the damage of this battle (Marincess Crown Tail).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn battle_damage_is_gained_before_it_is_avoided_and_its_amount_can_be_read() {
    let lp_change = |effects: &str| {
        let card = |owner, code, location, sequence, position| NewCard {
            team: owner,
            duelist: 0,
            controller: owner,
            code,
            location,
            sequence,
            position,
        };
        let (one, two) = (Player::One, Player::Two);
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
            .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
        for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
            let down = Position::FACEDOWN_DEFENSE;
            b = b.card(card(player, 3, Location::DECK, s, down));
        }
        let mut d = b.build().unwrap();
        for (i, name) in [(0, "c0"), (1, "c1")] {
            let h = d.cards[i].lua.clone();
            d.lua_mut().set_global_object(name, &h);
        }
        let script = format!(
            "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetCode({}); a:SetValue(1000); c0:RegisterEffect(a)
             function lasting(code, value, condition)
               local e = Effect.CreateEffect(c1); e:SetType({}); e:SetCode(code); e:SetProperty({})
               e:SetTargetRange(0, 1); e:SetValue(value)
               if condition then e:SetCondition(condition) end
               Duel.RegisterEffect(e, 0)
             end
             function damage() return Duel.GetBattleDamage(1) end
             {effects}",
            c::EFFECT_TYPE_SINGLE,
            c::EFFECT_UPDATE_ATTACK,
            c::EFFECT_TYPE_FIELD,
            0x800,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        let before = i64::from(d.field.players[1].lp);
        d.start();
        let mut attacked = false;
        for _ in 0..200 {
            let status = d.process();
            let mut last = 0;
            for f in crate::wire::frames(&d.take_messages()).unwrap() {
                last = u64::from(f[0]);
                attacked |= last == c::MSG_BATTLE;
            }
            if status == crate::Status::Awaiting {
                let answer: i32 = match last {
                    c::MSG_SELECT_BATTLECMD if attacked => break,
                    c::MSG_SELECT_IDLECMD => 6,
                    c::MSG_SELECT_BATTLECMD => 1,
                    _ => -1,
                };
                d.respond(&answer.to_le_bytes());
            }
        }
        assert!(attacked || effects.contains("gone"), "{:?}", d.error());
        i64::from(d.field.players[1].lp) - before
    };
    let (avoid, gain) = (c::EFFECT_AVOID_BATTLE_DAMAGE, c::EFFECT_REVERSE_DAMAGE);
    let full = -lp_change("");
    assert_eq!(full, 1000);
    assert_eq!(lp_change(&format!("lasting({avoid}, 1)")), 0);
    assert_eq!(
        lp_change(&format!("lasting({avoid}, 1) lasting({gain}, 1)")),
        full
    );
    for (limit, want) in [("> 0", 0), ("<= 0", -full)] {
        let only = format!("lasting({avoid}, 1, function() return damage() {limit} end)");
        assert_eq!(lp_change(&only), want, "{limit}");
    }
    // damage that will be gained is no damage to take (Konami Q&A 19942, md A98)
    let asks = format!(
        "local e = Effect.CreateEffect(c0); e:SetType({}); e:SetCode({})
         e:SetOperation(function() if Duel.GetBattleDamage(1) == 0 then Duel.SetLP(1, 1) end end)
         Duel.RegisterEffect(e, 0)",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        c::EVENT_PRE_DAMAGE_CALCULATE,
    );
    assert_eq!(lp_change(&asks), -full);
    assert_eq!(
        lp_change(&format!("{asks} lasting({gain}, 1)")),
        1 - 8000 + full
    );
    // and so is damage that "you take no damage" makes 0 (Konami Q&A 19011)
    let none = format!("lasting({}, 0)", c::EFFECT_CHANGE_DAMAGE);
    assert_eq!(lp_change(&none), 0);
    assert_eq!(lp_change(&format!("{asks} {none}")), 1 - 8000);
    // whether the monsters came to damage calculation, also known at the end of the Damage Step (Konami Q&A 19441)
    let end = |start: &str| {
        lp_change(&format!(
            "local function on(code, f)
                 local e = Effect.CreateEffect(c0); e:SetType({}); e:SetCode(code); e:SetOperation(f)
                 Duel.RegisterEffect(e, 0)
             end
             on({}, function() {start} end)
             on({}, function() Duel.SetLP(1, Duel.MdBattled() and 2 or 1) end)",
            c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            c::EVENT_BATTLE_START,
            c::EVENT_DAMAGE_STEP_END,
        ))
    };
    assert_eq!(end(""), 2 - 8000);
    assert_eq!(end("local gone = Duel.SendtoGrave(c0, 0x40)"), 1 - 8000);
}

/// A script can ask in which order the player picked the cards (md A87): S:P Little Knight returns them in it.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_script_can_read_the_order_of_the_picks() {
    for (first, second) in [("c1", "c2"), ("c2", "c1")] {
        let script = format!(
            "ran = 0
             local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
             a:SetOperation(function(e, tp)
                 Group.FromCards({first}):Select(tp, 1, 1, nil)
                 Group.FromCards({second}):Select(tp, 1, 1, nil)
                 if Duel.MdPicked(c0) == 0 and 0 < Duel.MdPicked({first})
                     and Duel.MdPicked({first}) < Duel.MdPicked({second}) then ran = 1 end
             end)
             c0:RegisterEffect(a)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 1),
            (11, Location::HAND, 0),
            (12, Location::HAND, 1),
        ];
        let (_, mut d) = original_run(&cards, &script, "", &[5, FIRST_CARD, FIRST_CARD]);
        assert_eq!(ran(&mut d), 1, "{:?}", d.error());
    }
}

/// `EVENT_CUSTOM + id` is the same number as the flag code of `id`: the trigger is no flag (md A88).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trigger_on_the_cards_own_event_is_no_flag() {
    let id = 300_205_004;
    let mut d = at_startup(
        Location::MZONE,
        &format!(
            "c0:RegisterEffect(effect({kind}, {event} + {id}))
             function startup()
                 if c0:GetFlagEffect({id}) == 0 and not c0:GetFlagEffectLabel({id}) then ran = ran + 1 end
                 c0:RegisterFlagEffect({id}, 0, 0, 1, 7)
                 if c0:GetFlagEffect({id}) == 1 and c0:GetFlagEffectLabel({id}) == 7 then ran = ran + 2 end
                 c0:SetFlagEffectLabel({id}, 8)
                 if c0:GetFlagEffectLabel({id}) == 8 then ran = ran + 4 end
             end",
            kind = c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_F,
            event = c::EVENT_CUSTOM,
        ),
    );
    assert_eq!(ran(&mut d), 7, "{:?}", d.error());
}

/// `Duel.Readjust` called by an effect that answers `EVENT_ADJUST` checks the field once more (md A88).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_adjust_effect_can_ask_for_another_check() {
    let run = |readjust: &str| {
        let script = format!(
            "ran = 0
             local a = Effect.CreateEffect(c0); a:SetType({}); a:SetCode({}); a:SetRange({})
             a:SetOperation(function() ran = ran + 1; if ran == 1 then {readjust} end end)
             c0:RegisterEffect(a)",
            FIELD | CONTINUOUS,
            c::EVENT_ADJUST,
            c::LOCATION_MZONE,
        );
        let (_, mut d) = original_run(&[(10, Location::MZONE, 0)], &script, "", &[]);
        ran(&mut d)
    };
    assert_eq!(run("Duel.Readjust()"), run("") + 1);
}

/// An optional "if this card leaves the field" of a card that went to the hand is asked about (md A88).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_returned_to_the_hand_can_answer_that_it_left() {
    let script = format!(
        "ran=0
         effect(c0,{},0,{},9,function(e)
             e:SetOperation(function(e,tp) Duel.SendtoHand(c0,nil,{}) end)
         end)
         effect(c0,{},{},0,8,function(e)
             e:SetProperty({})
             e:SetOperation(function(e,tp) ran=1 end)
         end)",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::REASON_EFFECT,
        c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_LEAVE_FIELD,
        0x1_0000, // EFFECT_FLAG_DELAY
    );
    let (log, mut d) = original_run(&[(11, Location::MZONE, 0)], &script, "", &[5, 1]);
    assert_eq!(
        ran(&mut d),
        1,
        "{:?} {:?}",
        d.error(),
        log.iter().map(|m| m[0]).collect::<Vec<_>>()
    );
}

/// "You can only control 1 ..." of a monster counts one that is an Equip Card (Konami Q&A 13840, md A93), unless its
/// script names the Monster Zone only.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_unique_monster_as_an_equip_card_is_counted() {
    for (place, want) in [("", 3), (",4", 1)] {
        let script = format!(
            "ran = 0
             function any() return true end
             c0:SetUniqueOnField(1, 0, any{place}); c1:SetUniqueOnField(1, 0, any{place})
             effect(c0, {}, 0, {}, 9, function(e)
                 e:SetOperation(function(e, tp)
                     if not c1:CheckUniqueOnField(tp, {}) then ran = ran + 1 end
                     if not c1:CheckUniqueOnField(tp, {}) then ran = ran + 2 end
                 end)
             end)",
            c::EFFECT_TYPE_IGNITION,
            c::LOCATION_MZONE,
            c::LOCATION_MZONE,
            c::LOCATION_SZONE,
        );
        let cards = [(11, Location::MZONE, 0), (11, Location::HAND, 0)];
        let (_, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{:?}", d.error());
    }
}

/// What "return it during the Standby Phase" left behind applies in the order it was made, not by the place of the card
/// that made it (md A90).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn lingering_effects_of_a_phase_apply_in_the_order_they_were_made() {
    let script = format!(
        "seen = 0
         for i, card in ipairs({{c1, c0, c1}}) do
             local e = Effect.CreateEffect(card)
             e:SetType({})
             e:SetCode({})
             e:SetCountLimit(1)
             e:SetOperation(function() seen = seen * 10 + i end)
             Duel.RegisterEffect(e, 0)
         end",
        c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        c::EVENT_PHASE | c::PHASE_END,
    );
    let cards = [(10, Location::MZONE, 0), (10, Location::MZONE, 1)];
    let (_, mut d) = original_run(&cards, &script, "", &[7]);
    assert_eq!(d.script_global_integer("seen").unwrap(), 123);
}

/// What a monster's own continuous effects do to itself ends after damage calculation when it is destroyed by battle: its ATK is
/// the original one again, and its "unaffected by other cards' effects" no longer keeps it from being banished (Konami Q&A 15013
/// and 16025, md A98).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn own_continuous_effects_end_with_destruction_by_battle() {
    for (attack, want) in [
        (2000, [1500, 1000]),
        (1500, [1500, 1000]),
        (1200, [1500, 1500]),
    ] {
        let card = |owner, code, location, sequence, position| NewCard {
            team: owner,
            duelist: 0,
            controller: owner,
            code,
            location,
            sequence,
            position,
        };
        let (one, two) = (Player::One, Player::Two);
        let up = Position::FACEUP_ATTACK;
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(one, 1, Location::MZONE, 0, up))
            .card(card(two, 2, Location::MZONE, 0, up));
        for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
            let down = Position::FACEDOWN_DEFENSE;
            b = b.card(card(player, 3, Location::DECK, s, down));
        }
        let mut d = b.build().unwrap();
        for i in 0..2 {
            let h = d.cards[i].lua.clone();
            d.lua_mut().set_global_object(&format!("c{i}"), &h);
        }
        let script = format!(
            "before = 0; after = 0
             local function on(card, code, value, range)
                 local a = Effect.CreateEffect(card); a:SetType({single}); a:SetCode(code); a:SetValue(value)
                 if range then a:SetProperty({flag}); a:SetRange({mz}) end
                 card:RegisterEffect(a)
             end
             on(c0, {set}, {attack}); on(c1, {base}, 1000); on(c1, {update}, 500, true)
             on(c1, {immune}, function(e, te) return te:GetOwner() ~= e:GetOwner() end, true)
             local function watch(code, what)
                 local e = Effect.CreateEffect(c0); e:SetType({watching}); e:SetCode(code); e:SetOperation(what)
                 Duel.RegisterEffect(e, 0)
             end
             watch({calculating}, function() before = c1:GetAttack() end)
             watch({battled}, function() after = c1:GetAttack() end)
             local m = Effect.CreateEffect(c0); m:SetType({field}); m:SetCode({redirect}); m:SetValue({removed})
             m:SetTargetRange(0xff, 0xff); Duel.RegisterEffect(m, 0)",
            single = c::EFFECT_TYPE_SINGLE,
            flag = crate::chain::eflag::SINGLE_RANGE,
            mz = c::LOCATION_MZONE,
            set = c::EFFECT_SET_ATTACK,
            base = c::EFFECT_SET_BASE_ATTACK,
            update = c::EFFECT_UPDATE_ATTACK,
            immune = c::EFFECT_IMMUNE_EFFECT,
            watching = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            calculating = c::EVENT_PRE_DAMAGE_CALCULATE,
            battled = c::EVENT_BATTLED,
            field = c::EFFECT_TYPE_FIELD,
            redirect = c::EFFECT_TO_GRAVE_REDIRECT,
            removed = c::LOCATION_REMOVED,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        let mut attacked = false;
        for _ in 0..200 {
            let status = d.process();
            let mut last = 0;
            for f in crate::wire::frames(&d.take_messages()).unwrap() {
                last = u64::from(f[0]);
                attacked |= last == c::MSG_BATTLE;
            }
            if status == crate::Status::Awaiting {
                match last {
                    c::MSG_SELECT_BATTLECMD if attacked => break,
                    c::MSG_SELECT_CARD => d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
                    c::MSG_SELECT_IDLECMD => d.respond(&6i32.to_le_bytes()),
                    c::MSG_SELECT_BATTLECMD => d.respond(&1i32.to_le_bytes()),
                    _ => d.respond(&(-1i32).to_le_bytes()),
                }
            }
        }
        let seen = ["before", "after"].map(|n| d.script_global_integer(n).unwrap());
        assert_eq!(seen, want, "{attack}: {:?}", d.error());
        let place = if attack < 1500 {
            c::LOCATION_MZONE
        } else {
            c::LOCATION_REMOVED
        };
        assert_eq!(u64::from(d.cards[1].location), place, "{attack}");
    }
}

/// "Any monster destroyed by battle with this card is banished instead" does not apply when the battle destroys that
/// monster too, unless the effect is another card's (md A90).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_destroyed_in_the_same_battle_redirects_nothing() {
    let run = |attack: u32, on: &str| {
        let card = |owner, code, location, sequence, position| NewCard {
            team: owner,
            duelist: 0,
            controller: owner,
            code,
            location,
            sequence,
            position,
        };
        let (one, two) = (Player::One, Player::Two);
        let up = Position::FACEUP_ATTACK;
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(one, 1, Location::MZONE, 0, up))
            .card(card(two, 2, Location::MZONE, 0, up))
            .card(card(one, 1, Location::MZONE, 1, up));
        for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
            let down = Position::FACEDOWN_DEFENSE;
            b = b.card(card(player, 3, Location::DECK, s, down));
        }
        let mut d = b.build().unwrap();
        for i in 0..3 {
            let h = d.cards[i].lua.clone();
            d.lua_mut().set_global_object(&format!("c{i}"), &h);
        }
        let script = format!(
            "for card, atk in pairs({{[c0] = {attack}, [c1] = 1000}}) do
                 local a = Effect.CreateEffect(card); a:SetType({single}); a:SetCode({}); a:SetValue(atk)
                 card:RegisterEffect(a)
             end
             function redirect(card)
                 local e = Effect.CreateEffect(card); e:SetCode({}); e:SetValue({}); return e
             end
             {on}",
            c::EFFECT_SET_ATTACK,
            c::EFFECT_BATTLE_DESTROY_REDIRECT,
            c::LOCATION_REMOVED,
            single = c::EFFECT_TYPE_SINGLE,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        let mut attacked = false;
        for _ in 0..200 {
            let status = d.process();
            let mut last = 0;
            for f in crate::wire::frames(&d.take_messages()).unwrap() {
                last = u64::from(f[0]);
                attacked |= last == c::MSG_BATTLE;
            }
            if status == crate::Status::Awaiting {
                match last {
                    c::MSG_SELECT_BATTLECMD if attacked => break,
                    c::MSG_SELECT_CARD => d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
                    c::MSG_SELECT_IDLECMD => d.respond(&6i32.to_le_bytes()),
                    c::MSG_SELECT_BATTLECMD => d.respond(&1i32.to_le_bytes()),
                    _ => d.respond(&(-1i32).to_le_bytes()),
                }
            }
        }
        assert!(attacked, "{:?}", d.error());
        [0, 1].map(|i: usize| u64::from(d.cards[i].location))
    };
    let (mz, gy, out) = (c::LOCATION_MZONE, c::LOCATION_GRAVE, c::LOCATION_REMOVED);
    let own = format!(
        "local e = redirect(c0); e:SetType({}); c0:RegisterEffect(e)",
        c::EFFECT_TYPE_SINGLE
    );
    assert_eq!(run(1500, &own), [mz, out]);
    assert_eq!(run(1000, &own), [gy, gy]);
    let of_another = format!(
        "local e = redirect(c2); e:SetType({}); e:SetRange({mz}); e:SetTargetRange({mz}, 0); c2:RegisterEffect(e)",
        c::EFFECT_TYPE_FIELD
    );
    assert_eq!(run(1500, &of_another), [mz, out]);
    assert_eq!(run(1000, &of_another), [gy, out]);
}

/// "No" to the special way to Tribute goes back to the choice between Summon and Set as well (md A90).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn no_to_the_way_of_a_summon_by_an_effect_goes_back_to_its_choice() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetRange({})
         a:SetOperation(function(e, tp) Duel.MdSummonOrSet(tp, Group.FromCards(c1), true, nil) end)
         c0:RegisterEffect(a)
         for _, code in ipairs({{{}, {}}}) do
             local e = Effect.CreateEffect(c1); e:SetType({}); e:SetCode(code); e:SetProperty(0x400)
             e:SetCondition(function(e, c) return true end)
             c1:RegisterEffect(e)
         end",
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE,
        c::EFFECT_LIMIT_SUMMON_PROC,
        c::EFFECT_LIMIT_SET_PROC,
        c::EFFECT_TYPE_SINGLE,
    );
    let cards = [(10, Location::MZONE, 1), (11, Location::HAND, 0)];
    let (down, up) = (c::POS_FACEDOWN_DEFENSE as i32, c::POS_FACEUP_ATTACK as i32);
    for (first, then, last) in [(down, up, c::MSG_SUMMONED), (up, down, c::MSG_SET)] {
        let answers = [5, FIRST_CARD, first, c::ASK_BACK, FIRST_CARD, then, 0];
        let (log, _) = original_run(&cards, &script, "", &answers);
        let (pick, place, way) = (
            c::MSG_SELECT_CARD,
            c::MSG_SELECT_POSITION,
            c::MSG_SELECT_OPTION,
        );
        let kinds = of_kinds(&log, &[pick, place, way, last]);
        assert_eq!(kinds, [pick, place, way, pick, place, way, last]);
    }
}

/// A forced quick effect of a Continuous Trap can also be used together with the card's activation, as Konami's notes say for
/// Lucky Chance (md A91).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_forced_quick_effect_is_used_together_with_the_activation_of_its_card() {
    let script = format!(
        "local a = Effect.CreateEffect(c0); a:SetType({}); a:SetCode({}); c0:RegisterEffect(a)
         effect(c0,{},{},{},7)
         effect(c1,{},0,{},9,function(e) e:SetCountLimit(1) end)",
        c::EFFECT_TYPE_ACTIVATE,
        c::EVENT_FREE_CHAIN,
        c::EFFECT_TYPE_QUICK_F,
        c::EVENT_CHAINING,
        c::LOCATION_SZONE,
        c::EFFECT_TYPE_IGNITION,
        c::LOCATION_MZONE
    );
    let cards = [(LASTING_TRAP, Location::SZONE, 0), (11, Location::MZONE, 0)];
    for (together, used) in [(1, 79), (0, 9)] {
        let (log, mut d) = original_run(&cards, &script, "", &[-1, -1, 5, 0, together]);
        assert_eq!(of_kinds(&log, &[c::MSG_SELECT_EFFECTYN]).len(), 1);
        assert_eq!(d.script_global_integer("used").unwrap(), used);
    }
}

/// "Also treated as ..." gives way to an effect that changes the Attribute (Konami Q&A 23483), a monster turned
/// face-down forgets where it was Summoned from (23467) and its Pendulum Summon (9238), and a copied effect tells nothing about itself (24121; md A93).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_attribute_origin_and_copied_effects() {
    let script = format!(
        "ran = 0
         local change = Effect.CreateEffect(c1); change:SetType({field}); change:SetCode({change})
         change:SetRange({mz}); change:SetTargetRange({mz}, {mz}); change:SetValue(1); c1:RegisterEffect(change)
         local own = Effect.CreateEffect(c0); own:SetType({single}); own:SetCode({add})
         own:SetProperty({single_range}); own:SetRange({mz}); own:SetValue(0x20); c0:RegisterEffect(own)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetTarget(function(e, tp, eg, ep, ev, re, r, rp, chk)
                 if chk == 0 then return true end
                 Duel.SetPossibleOperationInfo(0, {special}, nil, 1, 0, {gy})
                 if Duel.GetPossibleOperationInfo(0, {special}) then ran = ran | 1 end
                 Duel.ClearOperationInfo(0)
                 if not Duel.GetPossibleOperationInfo(0, {special}) then ran = ran | 2 end
             end)
             e:SetOperation(function()
                 if c0:GetAttribute() == 1 then ran = ran | 4 end
                 Duel.SpecialSummon(c2, 0x4a000000, 0, 0, false, false, {up})
                 if c2:IsSummonLocation({gy}) and c2:GetSummonType() == 0x4a000000 then ran = ran | 8 end
                 Duel.ChangePosition(c2, {down})
                 if not c2:IsSummonLocation({gy}) and c2:GetSummonType() == 0x40000000 then ran = ran | 16 end
             end)
         end)",
        field = c::EFFECT_TYPE_FIELD,
        single = c::EFFECT_TYPE_SINGLE,
        ignition = c::EFFECT_TYPE_IGNITION,
        change = c::EFFECT_CHANGE_ATTRIBUTE,
        add = c::EFFECT_ADD_ATTRIBUTE,
        single_range = crate::chain::eflag::SINGLE_RANGE,
        special = 0x200,
        mz = c::LOCATION_MZONE,
        gy = c::LOCATION_GRAVE,
        up = c::POS_FACEUP_ATTACK,
        down = c::POS_FACEDOWN_DEFENSE,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::GRAVE, 0),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 31, "{:?}", d.error());
}

/// "Negate the effects of all LIGHT monsters" on a monster that becomes LIGHT negates that monster alone, and a monster that is
/// LIGHT only by its own effect stays negated without being LIGHT (Konami Q&A 8421, 8405).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_negated_through_its_own_effect_stays_negated() {
    for (own, want) in [(true, 0b001), (false, 0b010)] {
        let script = format!(
            "ran = 0; wrong = 0
             local n = Effect.CreateEffect(c0); n:SetType({field}); n:SetCode({disable}); n:SetRange({mz})
             n:SetTargetRange({mz}, {mz}); n:SetTarget(function(_, c) return c:IsAttribute(16) end); c0:RegisterEffect(n)
             local function paint(card, code)
                 local e = Effect.CreateEffect(card); e:SetType({single}); e:SetCode(code); e:SetValue(16)
                 if code == {add} then e:SetProperty({range}); e:SetRange({mz}) end
                 card:RegisterEffect(e)
             end
             effect(c2, {ignition}, 0, {mz}, 9, function(e) e:SetCondition(function()
                 if times and (({own} and c0) or c1):IsDisabled() == false then wrong = wrong + 100 end
                 return true
             end) e:SetOperation(function()
                 times = (times or 0) + 1
                 if times == 1 then
                     if {own} then paint(c0, {change}); paint(c2, {change}) else paint(c1, {add}) end
                     return
                 end
                 local now = 0
                 for k, c in ipairs({{c0, c1}}) do if c:IsDisabled() then now = now | 1 << k - 1 end end
                 if times == 2 then ran = now elseif now ~= ran then wrong = wrong + 1 end
                 if c1:IsAttribute(16) then wrong = wrong + 10 end
                 if {own} then paint(c2, {change}) end
                 local x = Effect.CreateEffect(c2); x:SetType({single}); x:SetCode({disable}); c1:RegisterEffect(x); x:Reset()
                 x = Effect.CreateEffect(c2); x:SetType({single}); x:SetCode({disable}); c0:RegisterEffect(x); x:Reset()
             end) end)",
            field = c::EFFECT_TYPE_FIELD,
            single = c::EFFECT_TYPE_SINGLE,
            ignition = c::EFFECT_TYPE_IGNITION,
            disable = c::EFFECT_DISABLE,
            change = c::EFFECT_CHANGE_ATTRIBUTE,
            add = c::EFFECT_ADD_ATTRIBUTE,
            range = crate::chain::eflag::SINGLE_RANGE,
            mz = c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
        ];
        let (_, mut d) = original_run(&cards, &script, "", &[5; 6]);
        assert!(d.script_global_integer("times").unwrap() >= 5);
        let wrong = d.script_global_integer("wrong").unwrap();
        assert_eq!((ran(&mut d), wrong), (want, 0), "{own}");
    }
}

/// The card whose effect forbids to banish cannot itself be sent to the GY as a cost while cards are banished instead, another card
/// can (Konami Q&A 7973).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_that_forbids_banishing_does_not_protect_itself_on_its_way_out() {
    let script = format!(
        "ran = 0
         local function field(card, code, value)
             local e = Effect.CreateEffect(card); e:SetType({field}); e:SetCode(code); e:SetRange({mz})
             if value then
                 e:SetProperty(0x80); e:SetTargetRange(0xff, 0xff); e:SetValue(value)
             else
                 e:SetProperty(0x800); e:SetTargetRange(1, 1)
             end
             card:RegisterEffect(e)
         end
         field(c0, {cannot}); field(c1, {redirect}, {removed})
         effect(c2, {ignition}, 0, {mz}, 9, function(e) e:SetOperation(function()
             if not c0:IsAbleToGraveAsCost() then ran = ran | 1 end
             if c1:IsAbleToGraveAsCost() then ran = ran | 2 end
             if not c0:IsAbleToRemove() then ran = ran | 4 end
         end) end)",
        field = c::EFFECT_TYPE_FIELD,
        ignition = c::EFFECT_TYPE_IGNITION,
        cannot = c::EFFECT_CANNOT_REMOVE,
        redirect = c::EFFECT_TO_GRAVE_REDIRECT,
        removed = c::LOCATION_REMOVED,
        mz = c::LOCATION_MZONE,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::MZONE, 2),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 7, "{:?}", d.error());
}

/// A monster that would destroy itself fights the battle of the effect that Summoned it first (Konami Q&A 9227).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_battle_within_an_effect_comes_before_a_self_destruction() {
    let script = format!(
        "ran = 0
         doomed = false
         for i, card in ipairs({{c0, c1}}) do
             local e = Effect.CreateEffect(card); e:SetType({single}); e:SetCode({base})
             e:SetValue(1000 * i); card:RegisterEffect(e)
         end
         local own = Effect.CreateEffect(c1); own:SetType({single}); own:SetCode({destroy})
         own:SetProperty({single_range}); own:SetRange({mz}); own:SetCondition(function() return doomed end)
         c1:RegisterEffect(own)
         effect(c0, {ignition}, 0, {mz}, 9, function(e) e:SetOperation(function()
             doomed = true
             Duel.CalculateDamage(c0, c1)
             if c0:IsReason({battle}) or c0:IsStatus({by_battle}) then ran = ran | 1 end
             if not c1:IsReason({battle}) then ran = ran | 2 end
         end) end)",
        single = c::EFFECT_TYPE_SINGLE,
        ignition = c::EFFECT_TYPE_IGNITION,
        base = c::EFFECT_SET_BASE_ATTACK,
        destroy = c::EFFECT_SELF_DESTROY,
        single_range = crate::chain::eflag::SINGLE_RANGE,
        mz = c::LOCATION_MZONE,
        battle = c::REASON_BATTLE,
        by_battle = c::STATUS_BATTLE_DESTROYED,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(
        (ran(&mut d), d.cards[0].location, d.cards[1].location),
        (3, c::LOCATION_GRAVE as u8, c::LOCATION_GRAVE as u8),
        "{:?}",
        d.error()
    );
}

/// A new Level ends the changes before it for good (Konami Q&A 8984), and a top card shown by "Convulsion of Nature"
/// tells whether it can be sent to the GY as a cost (Q&A 8798; md A100).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_new_level_ends_the_earlier_changes_and_a_shown_top_card_can_be_a_cost() {
    let script = format!(
        "ran = 0
         local function change(code, value)
             local e = Effect.CreateEffect(c1); e:SetType({single}); e:SetCode(code); e:SetValue(value)
             e:SetReset({standard}); c0:RegisterEffect(e)
             return e
         end
         effect(c0, {ignition}, 0, {mz}, 9, function(e) e:SetOperation(function()
             local printed = c0:GetLevel()
             change({update}, 2)
             if c0:GetLevel() == printed + 2 then ran = ran | 1 end
             local set = change({set}, 9)
             change({update}, 1)
             if c0:GetLevel() == 10 then ran = ran | 2 end
             set:Reset()
             if c0:GetLevel() == printed + 1 then ran = ran | 4 end
             local away = Effect.CreateEffect(c1); away:SetType({field}); away:SetCode({redirect})
             away:SetProperty({ignore}); away:SetRange({mz}); away:SetTargetRange({all}, {all}); away:SetValue({out})
             away:SetTarget(function(_, c) return c:IsType(2) end)
             c1:RegisterEffect(away)
             if not Duel.IsPlayerCanDiscardDeckAsCost(0, 1) then ran = ran | 8 end
             local turn = Effect.CreateEffect(c1); turn:SetType({field}); turn:SetCode({reverse})
             turn:SetProperty({player}); turn:SetRange({mz}); turn:SetTargetRange(1, 1)
             c1:RegisterEffect(turn)
             Duel.AdjustInstantly()
         end) end)
         effect(c1, {ignition}, 0, {mz}, 9, function(e) e:SetOperation(function()
             if Duel.IsPlayerCanDiscardDeckAsCost(0, 1) then ran = ran | 16 end
         end) end)",
        single = c::EFFECT_TYPE_SINGLE,
        field = c::EFFECT_TYPE_FIELD,
        ignition = c::EFFECT_TYPE_IGNITION,
        standard = c::RESET_EVENT | 0x1fe0000,
        update = c::EFFECT_UPDATE_LEVEL,
        set = c::EFFECT_CHANGE_LEVEL,
        redirect = c::EFFECT_TO_GRAVE_REDIRECT,
        reverse = c::EFFECT_REVERSE_DECK,
        ignore = 0x80,
        player = 0x800,
        mz = c::LOCATION_MZONE,
        all = 0xff,
        out = c::LOCATION_REMOVED,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (_, mut d) = original_run(&cards, &script, "", &[5, (1 << 16) | 5]);
    assert_eq!(ran(&mut d), 31, "{:?}", d.error());
}

/// Only the first discard down to the hand limit lets effects be activated (Konami Q&A 24089, md A93).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_second_discard_to_the_hand_limit_opens_no_effect() {
    let script = format!(
        "ran = 0
         for _, card in ipairs({{c0, c1}}) do
             effect(card, {}, {}, nil, 1, function(e)
                 e:SetProperty({})
                 e:SetOperation(function() ran = ran + 1; Duel.Draw(0, 1, {}) end)
             end)
         end",
        c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_O,
        c::EVENT_TO_GRAVE,
        crate::chain::eflag::DELAY,
        c::REASON_EFFECT,
    );
    let cards = [(10, Location::HAND, 0), (10, Location::HAND, 1)];
    let answers = [7, FIRST_CARD, 1, FIRST_CARD, 1];
    let (log, mut d) = original_run(&cards, &script, "", &answers);
    assert_eq!(ran(&mut d), 1, "{:?}", d.error());
    let asked = [c::MSG_SELECT_EFFECTYN, c::MSG_SELECT_CARD];
    assert_eq!(
        of_kinds(&log, &asked),
        [
            c::MSG_SELECT_CARD,
            c::MSG_SELECT_EFFECTYN,
            c::MSG_SELECT_CARD
        ]
    );
}

/// A player activates only one trigger effect of a chain that Special Summons its own card from the hand
/// (Konami Q&A 24006, md A93).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn one_effect_of_a_chain_summons_its_own_card_from_the_hand() {
    for (mark, asked) in [("", 2), ("Duel.MdSummonsItself(e)", 1)] {
        let script = format!(
            "effect(c2, {ignition}, 0, {mz}, 9, function(e)
                 e:SetOperation(function(e) Duel.RaiseEvent(c2, {event}, e, 0, 0, 0, 0) end)
             end)
             for _, card in ipairs({{c0, c1}}) do
                 effect(card, {trigger}, {event}, {hand}, 1, function(e) {mark} end)
             end",
            ignition = c::EFFECT_TYPE_IGNITION,
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            event = c::EVENT_CUSTOM + 1,
            mz = c::LOCATION_MZONE,
            hand = c::LOCATION_HAND,
        );
        let cards = [
            (10, Location::HAND, 0),
            (11, Location::HAND, 1),
            (12, Location::MZONE, 0),
        ];
        let (log, _) = original_run(&cards, &script, "", &[5, 0, 0, 0, 0]);
        assert_eq!(
            of_kinds(&log, &[c::MSG_CHAINING]).len(),
            1 + asked,
            "{mark} {:?}",
            log.iter().map(|m| m[0]).collect::<Vec<_>>()
        );
    }
}

/// A second attack stops when the effect that allows it is negated before the Damage Step (Konami Q&A 11046, md A93).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_second_attack_needs_the_effect_that_allows_it() {
    for (negate, battles) in [("", 2), ("c0:RegisterEffect(stop)", 1)] {
        let card = |owner, code, location, sequence, position| NewCard {
            team: owner,
            duelist: 0,
            controller: owner,
            code,
            location,
            sequence,
            position,
        };
        let (one, two) = (Player::One, Player::Two);
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK));
        for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
            b = b.card(card(
                player,
                3,
                Location::DECK,
                s,
                Position::FACEDOWN_DEFENSE,
            ));
        }
        let mut d = b.build().unwrap();
        let h = d.cards[0].lua.clone();
        d.lua_mut().set_global_object("c0", &h);
        let script = format!(
            "local e = Effect.CreateEffect(c0); e:SetType({single}); e:SetCode({extra}); e:SetValue(1); c0:RegisterEffect(e)
             local attacks = 0
             local w = Effect.CreateEffect(c0); w:SetType({watch}); w:SetCode({announce})
             w:SetOperation(function()
                 attacks = attacks + 1
                 if attacks == 2 then
                     local stop = Effect.CreateEffect(c0); stop:SetType({single}); stop:SetCode({disable})
                     stop:SetProperty(0x400); {negate}
                 end
             end)
             Duel.RegisterEffect(w, 0)",
            single = c::EFFECT_TYPE_SINGLE,
            watch = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            extra = c::EFFECT_EXTRA_ATTACK,
            announce = c::EVENT_ATTACK_ANNOUNCE,
            disable = c::EFFECT_DISABLE,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        let (mut log, mut ended) = (Vec::new(), false);
        for _ in 0..300 {
            let status = d.process();
            let mut last = Vec::new();
            for f in crate::wire::frames(&d.take_messages()).unwrap() {
                last = f.to_vec();
                log.push(u64::from(f[0]));
            }
            if status == crate::Status::Awaiting {
                let answer: i32 = match u64::from(last[0]) {
                    c::MSG_SELECT_IDLECMD if ended => break,
                    c::MSG_SELECT_IDLECMD => 6,
                    // attack while there is a monster that can
                    c::MSG_SELECT_BATTLECMD if last[6..10] != [0; 4] => 1,
                    c::MSG_SELECT_BATTLECMD => {
                        ended = true;
                        2
                    }
                    _ => -1,
                };
                d.respond(&answer.to_le_bytes());
            }
        }
        assert_eq!(d.error(), None);
        let fought = log.iter().filter(|&&m| m == c::MSG_BATTLE).count();
        assert_eq!(fought, battles, "{log:?}");
    }
}

/// "Cannot be responded to when Summoned" counts after the chain of an effect that Summons, if no other link resolves in
/// between (Konami Q&A 8159, md A93).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn no_response_to_a_summon_by_an_effect_of_the_first_link() {
    for (links, responses) in [(1, 0), (2, 1)] {
        // c0 Summons c1 as chain link `links`; c2 answers a Special Summon
        let script = format!(
            "local function summon() Duel.SpecialSummon(c1, 0, 0, 0, false, false, {up}) end
             if {links} == 1 then
                 effect(c0, {ignition}, 0, {mz}, 1, function(e) e:SetOperation(summon) end)
             else
                 effect(c0, {ignition}, 0, {mz}, 1)
                 effect(c3, {quick}, {chaining}, {mz}, 2, function(e)
                     e:SetCountLimit(1)
                     e:SetOperation(summon)
                 end)
             end
             effect(c1, {own}, {special}, nil, 3, function(e)
                 e:SetOperation(function() Duel.SetChainLimitTillChainEnd(aux_false) end)
             end)
             effect(c2, {trigger}, {special}, {mz}, 4)",
            ignition = c::EFFECT_TYPE_IGNITION,
            quick = c::EFFECT_TYPE_QUICK_F,
            chaining = c::EVENT_CHAINING,
            own = c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_CONTINUOUS,
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F,
            special = c::EVENT_SPSUMMON_SUCCESS,
            mz = c::LOCATION_MZONE,
            up = c::POS_FACEUP_ATTACK,
        );
        let script = format!("function aux_false() return false end {script}");
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::GRAVE, 0),
            (12, Location::MZONE, 1),
            (14, Location::MZONE, 2),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[5]);
        let used = d.script_global_integer("used").unwrap().to_string();
        assert_eq!(used.matches('4').count(), responses, "{used} {links}");
        assert_eq!(of_kinds(&log, &[c::MSG_CHAINING]).len(), links + responses);
    }
}

/// More of Konami's rulings (md A93): a card banished because it leaves the field is told apart from one "banished by this
/// effect" (23973) by its reason, "cannot
/// activate its effects" counts for an unaffected monster (22769), a bonus that did not apply yet comes on top of a halved
/// ATK (19230), and control for a limited time ends with a temporary banishment (17476).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_banishing_immunity_atk_and_control() {
    let script = format!(
        "ran = 0; bonus = false
         local function own(card, code, value, more)
             local e = Effect.CreateEffect(card); e:SetType({single}); e:SetCode(code); e:SetProperty({range})
             e:SetRange({mz}); e:SetValue(value); if more then more(e) end; card:RegisterEffect(e)
         end
         own(c1, {leave}, {removed}, function(e) e:SetProperty(0) end)
         own(c2, {immune}, function(e, te) return te:GetOwner() ~= c2 end)
         own(c3, {update}, 300, function(e) e:SetCondition(function() return bonus end) end)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetOperation(function(e)
                 if Duel.Remove(c1, {up}, {effect}) == 1 and c1:IsReason({redirect}) then ran = ran | 1 end
                 local function on(card, code, value)
                     local n = Effect.CreateEffect(c0); n:SetType({single}); n:SetCode(code); n:SetValue(value)
                     n:SetReset({reset}); card:RegisterEffect(n)
                 end
                 on(c2, {trigger}, 1); on(c2, {update}, 500)
                 if c2:IsHasEffect({trigger}) and c2:GetAttack() == 0 then ran = ran | 2 end
                 on(c3, {set}, 900); bonus = true
                 if c3:GetAttack() == 1200 then ran = ran | 4 end
                 on(c3, {set}, 600)
                 if c3:GetAttack() == 600 then ran = ran | 8 end
                 Duel.GetControl(c4, 1, {end_phase}, 1)
                 if c4:IsControler(1) then ran = ran | 16 end
                 Duel.Remove(c4, {up}, {effect} | {temporary}); Duel.ReturnToField(c4)
                 Duel.AdjustInstantly(c4)
             end)
         end)
         effect(c0, {ignition}, 0, {mz}, 8, function(e)
             e:SetOperation(function() if c4:IsControler(0) then ran = ran | 32 end end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        range = crate::chain::eflag::SINGLE_RANGE,
        mz = c::LOCATION_MZONE,
        leave = c::EFFECT_LEAVE_FIELD_REDIRECT,
        removed = c::LOCATION_REMOVED,
        immune = c::EFFECT_IMMUNE_EFFECT,
        update = c::EFFECT_UPDATE_ATTACK,
        ignition = c::EFFECT_TYPE_IGNITION,
        up = c::POS_FACEUP,
        effect = c::REASON_EFFECT,
        temporary = c::REASON_TEMPORARY,
        redirect = c::REASON_REDIRECT,
        reset = c::RESET_EVENT | 0x1fe_0000,
        trigger = c::EFFECT_CANNOT_TRIGGER,
        set = c::EFFECT_SET_ATTACK_FINAL,
        end_phase = c::PHASE_END,
    );
    let cards: Vec<_> = (0..5).map(|i| (10 + i, Location::MZONE, i)).collect();
    let (_, mut d) = original_run(&cards, &script, "", &[5, 0x1_0005]);
    assert_eq!(ran(&mut d), 63, "{:?}", d.error());
}

/// A victory by a card's effect is settled before the LP that reached 0 in the same effect (Konami Q&A 233 and 6184), and a
/// continuous effect that must be applied comes before one its player may leave out (Q&A 7516) (md A101).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_win_by_effect_beats_lp_and_forced_effects_beat_optional_ones() {
    let script = format!(
        "ran = 0
         local function watch(card, code, number, flag, flag2, what)
             effect(card, {watching}, code, {mz}, number, function(e) e:SetProperty(flag, flag2); e:SetOperation(what) end)
         end
         watch(c1, {solving}, 1, 0, {optional}, function() ran = ran * 10 + 1 end)
         watch(c1, {solving}, 2, 0, 0, function() ran = ran * 10 + 2 end)
         watch(c1, {damage}, 3, {delay}, 0, function() Duel.Win(0, 0x10) end)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetCountLimit(1); e:SetOperation(function() Duel.Damage(0, 8000, 0x40) end)
         end)",
        watching = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        solving = c::EVENT_CHAIN_SOLVING,
        damage = c::EVENT_DAMAGE,
        optional = crate::chain::eflag::FLAG2_MD_OPTIONAL,
        delay = crate::chain::eflag::DELAY,
        ignition = c::EFFECT_TYPE_IGNITION,
        mz = c::LOCATION_MZONE,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (log, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 21);
    let chain = log.iter().position(|f| u64::from(f[0]) == c::MSG_CHAINING);
    let won = log[chain.unwrap()..]
        .iter()
        .find(|f| u64::from(f[0]) == c::MSG_WIN);
    assert_eq!(won.unwrap()[..], [c::MSG_WIN as u8, 0, 0x10]);
}

/// What the cost of a monster's own Special Summon made illegal is destroyed before that monster arrives (Konami Q&A 7970,
/// md A101).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_summoning_cost_destroys_before_the_monster_arrives() {
    let script = format!(
        "ran = 0; paid = false
         local own = Effect.CreateEffect(c1); own:SetType({single}); own:SetCode({selfdes}); own:SetProperty({range})
         own:SetRange({mz}); own:SetCondition(function() return paid end); c1:RegisterEffect(own)
         effect(c2, {field}, {proc}, {hand}, 1, function(e)
             e:SetProperty({uncopyable}); e:SetCondition(function(e, c) return true end)
             e:SetOperation(function() paid = true end)
         end)
         effect(c0, {watching}, {destroyed}, {mz}, 2, function(e)
             e:SetOperation(function() ran = c2:IsLocation({hand}) and 1 or 2 end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        selfdes = c::EFFECT_SELF_DESTROY,
        range = crate::chain::eflag::SINGLE_RANGE,
        field = c::EFFECT_TYPE_FIELD,
        proc = c::EFFECT_SPSUMMON_PROC,
        uncopyable = 0x40000,
        watching = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        destroyed = c::EVENT_DESTROYED,
        mz = c::LOCATION_MZONE,
        hand = c::LOCATION_HAND,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::HAND, 0),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[1, 1]);
    assert_eq!(ran(&mut d), 1);
    assert_eq!(u64::from(d.cards[2].location), c::LOCATION_MZONE);
}

/// A Trap Monster that returns from a temporary banishment is no monster anymore and leaves at once, but "this card is
/// destroyed while ..." still sees it (Konami Q&A 10921, md A98).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_returning_trap_monster_is_seen_before_it_leaves() {
    let script = format!(
        "ran = 0; watch = false
         local own = Effect.CreateEffect(c2); own:SetType({single}); own:SetCode({selfdes}); own:SetProperty({range})
         own:SetRange({mz}); own:SetCondition(function() return watch and c1:IsLocation({mz}) end); c2:RegisterEffect(own)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetCountLimit(1); e:SetOperation(function(e)
                 if c1:IsLocation({mz}) then ran = ran | 1 end
                 Duel.Remove(c1, {up}, {effect} | {temporary}); watch = true; Duel.ReturnToField(c1)
                 if c1:IsLocation({grave}) then ran = ran | 2 end
                 if c2:IsLocation({grave}) then ran = ran | 4 end
             end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        selfdes = c::EFFECT_SELF_DESTROY,
        range = crate::chain::eflag::SINGLE_RANGE,
        ignition = c::EFFECT_TYPE_IGNITION,
        mz = c::LOCATION_MZONE,
        grave = c::LOCATION_GRAVE,
        up = c::POS_FACEUP,
        effect = c::REASON_EFFECT,
        temporary = c::REASON_TEMPORARY,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (TRAP, Location::MZONE, 1),
        (11, Location::MZONE, 2),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 7, "{:?}", d.error());
}

/// A monster that returned to the Extra Deck and is Summoned by an effect keeps neither the materials of its earlier
/// Summon nor what it gained from them (Konami Q&A 8049, md A93); materials given to it in the Extra Deck stay.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn materials_of_an_earlier_summon_are_forgotten_in_the_extra_deck() {
    let script = format!(
        "ran = 0; seen = -1
         local check = Effect.CreateEffect(c1); check:SetType({single}); check:SetCode({material})
         check:SetValue(function(e, c) seen = c:GetMaterialCount() end); c1:RegisterEffect(check)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetOperation(function(e)
                 c1:SetMaterial(Group.FromCards(c2))
                 Duel.SpecialSummon(c1, {fusion}, 0, 0, true, true, {attack}, 2)
                 if c1:GetMaterialCount() == 1 and seen == 1 then ran = ran | 1 end
                 Duel.SendtoDeck(c1, nil, 0, {effect})
                 if c1:IsLocation({extra}) and c1:GetMaterialCount() == 1 then ran = ran | 2 end
                 Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack}, 2)
                 if c1:IsLocation({mz}) and c1:GetMaterialCount() == 0 and seen == 0 then ran = ran | 4 end
             end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        material = c::EFFECT_MATERIAL_CHECK,
        ignition = c::EFFECT_TYPE_IGNITION,
        mz = c::LOCATION_MZONE,
        fusion = 0x4300_0000u32,
        attack = c::POS_FACEUP_ATTACK,
        effect = c::REASON_EFFECT,
        extra = c::LOCATION_EXTRA,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (FUSION, Location::EXTRA, 0),
        (11, Location::GRAVE, 0),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 7, "{:?}", d.error());
}

/// More of Konami's rulings (md A93): "cannot be targeted" counts for an unaffected monster (10683), a race given with the
/// Summon gives way to a continuous one that was there before (23446), and an ATK gain that a negation ends does not wait
/// for the end of the negation (24053).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_targeting_races_and_gains_of_negated_monsters() {
    let script = format!(
        "ran = 0
         local function one(owner, card, code, value, reset, range)
             local e = Effect.CreateEffect(owner); e:SetType({single}); e:SetCode(code); e:SetValue(value)
             if range then e:SetProperty({range}); e:SetRange({mz}) end
             if reset then e:SetReset(reset) end
             card:RegisterEffect(e); return e
         end
         one(c1, c1, {immune}, function(e, te) return te:GetOwner() ~= c1 end, nil, true)
         local f = Effect.CreateEffect(c0); f:SetType({field}); f:SetCode({no_target}); f:SetRange({mz})
         f:SetTargetRange({mz}, 0); f:SetTarget(function(e, c) return c == c1 end); f:SetValue(1); c0:RegisterEffect(f)
         local n = Effect.CreateEffect(c0); n:SetType({field}); n:SetCode({race}); n:SetRange({mz})
         n:SetTargetRange({mz}, {mz}); n:SetTarget(function(e, c) return c == c2 end); n:SetValue(2); c0:RegisterEffect(n)
         effect(c0, {ignition}, 0, {mz}, 9, function(e)
             e:SetOperation(function(e)
                 if not c1:IsCanBeEffectTarget(e) then ran = ran | 1 end
                 Duel.SpecialSummonStep(c2, 0, 0, 0, true, true, {attack}, 4)
                 one(c0, c2, {race}, 4, {reset})
                 Duel.SpecialSummonComplete()
                 if c2:GetRace() == 2 then ran = ran | 2 end
                 f:Reset(); n:Reset()
                 if c2:GetRace() == 4 then ran = ran | 4 end
                 local off = one(c0, c3, {disable}, 0, {reset}); Duel.AdjustInstantly(c3)
                 one(c3, c3, {update}, 200, {reset} | {reset_disable}); one(c0, c3, {update}, 50, {reset})
                 if c3:IsDisabled() and c3:GetAttack() == 50 then ran = ran | 8 end
                 off:Reset(); Duel.AdjustInstantly(c3)
                 if not c3:IsDisabled() and c3:GetAttack() == 50 then ran = ran | 16 end
             end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        field = c::EFFECT_TYPE_FIELD,
        range = crate::chain::eflag::SINGLE_RANGE,
        mz = c::LOCATION_MZONE,
        immune = c::EFFECT_IMMUNE_EFFECT,
        no_target = c::EFFECT_CANNOT_BE_EFFECT_TARGET,
        race = c::EFFECT_CHANGE_RACE,
        ignition = c::EFFECT_TYPE_IGNITION,
        attack = c::POS_FACEUP_ATTACK,
        reset = c::RESET_EVENT | 0x1fe_0000,
        disable = c::EFFECT_DISABLE,
        update = c::EFFECT_UPDATE_ATTACK,
        reset_disable = c::RESET_DISABLE,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::GRAVE, 0),
        (13, Location::MZONE, 3),
    ];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 31, "{:?}", d.error());
}

/// A monster whose own text makes it unaffected is negated by a continuous effect that was there before it, but not by a
/// later one (Konami Q&A 14636, md A94).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_continuous_negation_from_before_beats_the_own_protection() {
    for (code, want) in [(IMMUNE, 1 | 4), (11, 1 | 2)] {
        let script = format!(
            "ran = 0
             local function negate(number)
                 local n = Effect.CreateEffect(c0); n:SetType({field}); n:SetCode({disable})
                 n:SetTargetRange({mz}, 0); n:SetTarget(function(e, c) return c == c1 end); Duel.RegisterEffect(n, 0)
                 return n
             end
             effect(c0, {ignition}, 0, {mz}, 9, function(e)
                 e:SetOperation(function(e)
                     local n = negate()
                     Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack}, 4); Duel.AdjustInstantly(c1)
                     if c1:IsDisabled() then ran = ran | 1 else ran = ran | 16 end
                     n:Reset(); Duel.AdjustInstantly(c1)
                     if c1:IsDisabled() then ran = ran | 32 end
                     negate(); Duel.AdjustInstantly(c1)
                     if c1:IsDisabled() then ran = ran | 2 else ran = ran | 4 end
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            disable = c::EFFECT_DISABLE,
            mz = c::LOCATION_MZONE,
            ignition = c::EFFECT_TYPE_IGNITION,
            attack = c::POS_FACEUP_ATTACK,
        );
        let own = format!(
            "c{code} = c{code} or {{}}
             function c{code}.initial_effect(c)
                 local e = Effect.CreateEffect(c); e:SetType({single}); e:SetCode({immune}); e:SetProperty({range})
                 e:SetRange({mz}); e:SetValue(function(e, te) return te:GetOwner() ~= e:GetOwner() end); c:RegisterEffect(e)
             end",
            single = c::EFFECT_TYPE_SINGLE,
            immune = c::EFFECT_IMMUNE_EFFECT,
            range = crate::chain::eflag::SINGLE_RANGE,
            mz = c::LOCATION_MZONE,
        );
        let cards = [(10, Location::MZONE, 0), (code, Location::GRAVE, 0)];
        let (_, mut d) = original_run(&cards, &script, &own, &[5]);
        assert_eq!(ran(&mut d), want, "{code}: {:?}", d.error());
    }
}

/// While a Flip Summon can still be negated the monster is a face-up monster, and nothing is negated once it is gone or
/// face-down (Konami Q&A 24013, md A94).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_being_flip_summoned_can_be_targeted() {
    // the answers: Flip Summon, the negation, then the chained effect or none; what the chained effect does; and the result
    const FLIP: i32 = 0x1_0002; // the second of the monsters that can change their position
    let set = "Duel.ChangePosition(c1, 8)";
    let hand = "Duel.SendtoHand(c1, nil, 0x40)";
    for (answers, does, want) in [
        (&[FLIP, 0, 0][..], set, 1 | 2 | 16),
        (&[FLIP, 0, 0][..], hand, 1 | 2 | 32),
        (&[FLIP, 0, -1][..], set, 4 | 64),
        (&[FLIP, -1][..], set, 8),
    ] {
        let script = format!(
            "ran = 0
             effect(c0, {quick}, {flip}, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     if Duel.NegateSummon(c1) > 0 then ran = ran | 4; Duel.Destroy(c1, 0x40) else ran = ran | 2 end
                     if c1:IsLocation({mz}) and c1:IsFacedown() then ran = ran | 16 end
                     if c1:IsLocation({hand}) then ran = ran | 32 end
                     if c1:IsLocation({grave}) then ran = ran | 64 end
                 end)
             end)
             effect(c2, {quick}, {chaining}, {mz}, 2, function(e)
                 e:SetCountLimit(1); e:SetProperty({target})
                 e:SetTarget(function(e, tp, eg, ep, ev, re, r, rp, chk)
                     if chk == 0 then return c1:IsCanBeEffectTarget(e) and c1:IsFaceup() and c1:IsLocation({mz}) end
                     Duel.SetTargetCard(c1)
                 end)
                 e:SetOperation(function(e) if c1:IsRelateToEffect(e) then ran = ran | 1; {does} end end)
             end)
             effect(c2, {follow}, {flipped}, {mz}, 3, function(e)
                 e:SetOperation(function() ran = ran | 8 end)
             end)",
            quick = c::EFFECT_TYPE_QUICK_O | c::EFFECT_TYPE_FIELD,
            follow = c::EFFECT_TYPE_CONTINUOUS | c::EFFECT_TYPE_FIELD,
            flip = c::EVENT_FLIP_SUMMON,
            flipped = c::EVENT_FLIP_SUMMON_SUCCESS,
            chaining = c::EVENT_CHAINING,
            target = 0x10,
            mz = c::LOCATION_MZONE,
            hand = c::LOCATION_HAND,
            grave = c::LOCATION_GRAVE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (HIDDEN, Location::MZONE, 1),
            (11, Location::MZONE, 2),
        ];
        let (log, mut d) = original_run(&cards, &script, "", answers);
        let asked: Vec<_> = log.iter().map(|f| f[0]).collect();
        assert_eq!(ran(&mut d), want, "{answers:?} {does}: {asked:?}");
    }
}

/// A Gemini monster that is Summoned again is on the field while that Summon can be negated: "destroy" destroys a monster on
/// the field (Konami Q&A 281, md A98).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_gemini_monster_summoned_again_is_on_the_field() {
    // the answers: the Summon, the negation, then the chained effect or none; what the chained effect does; and the result
    const AGAIN: i32 = 0x5_0000; // the sixth monster that can be Summoned, after the five in the hand
    let set = "Duel.ChangePosition(c1, 8)";
    let hand = "Duel.SendtoHand(c1, nil, 0x40)";
    for (answers, does, want) in [
        (&[AGAIN, 0, 0][..], set, 1 | 2 | 16),
        (&[AGAIN, 0, 0][..], hand, 1 | 2 | 32),
        (&[AGAIN, 0, -1][..], set, 4 | 64),
        (&[AGAIN, -1][..], set, 8),
    ] {
        let script = format!(
            "ran = 0
             local g = Effect.CreateEffect(c1); g:SetType({single}); g:SetCode({gemini}); c1:RegisterEffect(g)
             effect(c0, {quick}, {flip}, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     if Duel.NegateSummon(c1) > 0 then ran = ran | 4; Duel.Destroy(c1, 0x40) else ran = ran | 2 end
                     if c1:IsLocation({mz}) and c1:IsFacedown() then ran = ran | 16 end
                     if c1:IsLocation({hand}) then ran = ran | 32 end
                     if c1:IsLocation({grave}) then ran = ran | 64 end
                 end)
             end)
             effect(c2, {quick}, {chaining}, {mz}, 2, function(e)
                 e:SetCountLimit(1); e:SetProperty({target})
                 e:SetTarget(function(e, tp, eg, ep, ev, re, r, rp, chk)
                     if chk == 0 then return c1:IsCanBeEffectTarget(e) and c1:IsFaceup() and c1:IsLocation({mz}) end
                     Duel.SetTargetCard(c1)
                 end)
                 e:SetOperation(function(e) if c1:IsRelateToEffect(e) then ran = ran | 1; {does} end end)
             end)
             effect(c2, {follow}, {flipped}, {mz}, 3, function(e)
                 e:SetOperation(function() if c1:IsGeminiState() then ran = ran | 8 end end)
             end)",
            single = c::EFFECT_TYPE_SINGLE,
            gemini = c::EFFECT_GEMINI_SUMMONABLE,
            quick = c::EFFECT_TYPE_QUICK_O | c::EFFECT_TYPE_FIELD,
            follow = c::EFFECT_TYPE_CONTINUOUS | c::EFFECT_TYPE_FIELD,
            flip = c::EVENT_SUMMON,
            flipped = c::EVENT_SUMMON_SUCCESS,
            chaining = c::EVENT_CHAINING,
            target = 0x10,
            mz = c::LOCATION_MZONE,
            hand = c::LOCATION_HAND,
            grave = c::LOCATION_GRAVE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (12, Location::MZONE, 1),
            (11, Location::MZONE, 2),
        ];
        let (log, mut d) = original_run(&cards, &script, "", answers);
        let asked: Vec<_> = log.iter().map(|f| f[0]).collect();
        assert_eq!(ran(&mut d), want, "{answers:?} {does}: {asked:?}");
    }
}

/// "If this card is sent to the GY while equipped" finds the monster it was equipped to, and "no damage of N or less"
/// looks at the doubled damage (Konami Q&A 16346) (md A95).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_a_lost_equip_target_and_doubled_damage() {
    let script = format!(
        "ran = 0
         local function change(value, delay)
             local e = Effect.CreateEffect(c0); e:SetType({field}); e:SetCode({change}); e:SetTargetRange(1, 0)
             e:SetProperty({player} | delay)
             e:SetValue(value); Duel.RegisterEffect(e, 0)
         end
         effect(c1, {single}, {leave}, nil, 2, function(e)
             e:SetProperty({delay}); e:SetCondition(function() return c1:GetPreviousEquipTarget() == c0 end)
             e:SetOperation(function() ran = ran | 1 end)
         end)
         effect(c0, {ignition}, 0, {mz}, 1, function(e)
             e:SetCountLimit(1); e:SetOperation(function(e, tp)
                 change(function(e, re, val) return val <= 2000 and 0 or val end, {delay})
                 change(function(e, re, val) return val * 2 end, 0)
                 Duel.Damage(tp, 500, 0x40)
                 if Duel.GetLP(tp) == 8000 then ran = ran | 2 end
                 Duel.Damage(tp, 1500, 0x40)
                 if Duel.GetLP(tp) == 5000 then ran = ran | 4 end
                 Duel.Equip(tp, c1, c0)
                 Duel.Destroy(c1, 0x40)
             end)
         end)",
        field = c::EFFECT_TYPE_FIELD,
        single = c::EFFECT_TYPE_TRIGGER_F | c::EFFECT_TYPE_SINGLE,
        ignition = c::EFFECT_TYPE_IGNITION,
        change = c::EFFECT_CHANGE_DAMAGE,
        leave = c::EVENT_LEAVE_FIELD,
        player = 0x800,
        delay = crate::chain::eflag::DELAY,
        mz = c::LOCATION_MZONE,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::GRAVE, 0)];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 7, "{:?}", d.error());
}

/// "When this card leaves the field" of a monster that was an Equip Card is the effect of a Spell (Konami Q&A 16312,
/// md A95).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_equipped_as_a_spell_leaves_as_a_spell() {
    let script = format!(
        "ran = 0
         effect(c1, {leaving}, {leave}, nil, 2, function(e)
             e:SetOperation(function(e) if e:IsActiveType(2) and not e:IsActiveType(1) then ran = ran | 1 end end)
         end)
         effect(c0, {ignition}, 0, {mz}, 1, function(e)
             e:SetCountLimit(1); e:SetOperation(function(e, tp)
                 Duel.Equip(tp, c1, c0)
                 Duel.Destroy(c1, 0x40)
             end)
         end)",
        leaving = c::EFFECT_TYPE_CONTINUOUS | c::EFFECT_TYPE_SINGLE,
        ignition = c::EFFECT_TYPE_IGNITION,
        leave = c::EVENT_LEAVE_FIELD,
        mz = c::LOCATION_MZONE,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::GRAVE, 0)];
    let (_, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 1, "{:?}", d.error());
}

/// Battle damage that "becomes N" holds against "all damage is halved" (Konami Q&A 21199, md A94), and damage taken in
/// place of the other player is not inflicted back by "the opponent also takes it" (Konami Q&A 12398, md A95).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_battle_damage() {
    let halved = "on_player(1, CHANGE, function(e, re, val) return val // 2 end)";
    let fixed = "on_card(CHANGE_BATTLE, 300); ";
    let reflected = "on_player(1, REFLECT, 1); on_card(ALSO, 1)";
    // half of 1001 is rounded up (Konami Q&A 23944, md A100)
    let odd = "on_card(100, 1); on_card(CHANGE_BATTLE, 0x80000001)";
    for (setup, want) in [
        ("", [8000, 7000]),
        (halved, [8000, 7500]),
        (&*format!("{fixed}{halved}"), [8000, 7700]),
        (reflected, [7000, 8000]),
        (odd, [8000, 7499]),
    ] {
        let card = |owner, code, location, sequence, position| NewCard {
            team: owner,
            duelist: 0,
            controller: owner,
            code,
            location,
            sequence,
            position,
        };
        let (one, two) = (Player::One, Player::Two);
        let mut b = Duel::builder(Data)
            .seed([1, 2, 3, 4])
            .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
            .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK));
        for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
            b = b.card(card(
                player,
                3,
                Location::DECK,
                s,
                Position::FACEDOWN_DEFENSE,
            ));
        }
        let mut d = b.build().unwrap();
        let h = d.cards[0].lua.clone();
        d.lua_mut().set_global_object("c0", &h);
        let script = format!(
            "local CHANGE, CHANGE_BATTLE, REFLECT, ALSO = {change}, {battle}, {reflect}, {also}
             local function on_card(code, value)
                 local e = Effect.CreateEffect(c0); e:SetType({single}); e:SetCode(code); e:SetValue(value)
                 c0:RegisterEffect(e)
             end
             local function on_player(player, code, value)
                 local e = Effect.CreateEffect(c0); e:SetType({field}); e:SetCode(code); e:SetProperty(0x800)
                 e:SetTargetRange(1, 0); e:SetValue(value); Duel.RegisterEffect(e, player)
             end
             on_card({attack}, 1000)
             {setup}",
            change = c::EFFECT_CHANGE_DAMAGE,
            battle = c::EFFECT_CHANGE_BATTLE_DAMAGE,
            reflect = c::EFFECT_REFLECT_BATTLE_DAMAGE,
            also = c::EFFECT_ALSO_BATTLE_DAMAGE,
            single = c::EFFECT_TYPE_SINGLE,
            field = c::EFFECT_TYPE_FIELD,
            attack = c::EFFECT_UPDATE_ATTACK,
        );
        assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
        d.start();
        for _ in 0..300 {
            let status = d.process();
            let frames = d.take_messages();
            let last = crate::wire::frames(&frames)
                .unwrap()
                .last()
                .map(|f| f.to_vec())
                .unwrap_or_default();
            if status == crate::Status::Awaiting {
                let answer: i32 = match u64::from(last[0]) {
                    c::MSG_SELECT_IDLECMD => 6,
                    c::MSG_SELECT_BATTLECMD if last[6..10] != [0; 4] => 1,
                    c::MSG_SELECT_BATTLECMD => break,
                    _ => -1,
                };
                d.respond(&answer.to_le_bytes());
            }
        }
        assert_eq!(d.error(), None);
        let lp = [0, 1].map(|p: usize| d.field.players[p].lp);
        assert_eq!(lp, want, "{setup}");
    }
}

/// "Macro Cosmos" or "Banisher of the Light" sent to the GY together with other cards banishes none of them (Konami
/// Q&A 14592, 22222, 6175).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_banisher_that_leaves_together_banishes_nothing() {
    for (sent, want) in [("c1", 2), ("c0", 1), ("Group.FromCards(c0, c1)", 1)] {
        let script = format!(
            "ran = 0
             local r = Effect.CreateEffect(c0); r:SetType({field}); r:SetCode({redirect}); r:SetRange({mz})
             r:SetProperty({flags}); r:SetTargetRange(0xff, 0xff); r:SetValue({removed}); c0:RegisterEffect(r)
             effect(c2, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SendtoGrave({sent}, 0x40)
                     local c = c1:IsLocation({mz}) and c0 or c1
                     ran = c:IsLocation({grave}) and 1 or c:IsLocation({removed}) and 2 or 3
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            ignition = c::EFFECT_TYPE_IGNITION,
            redirect = c::EFFECT_TO_GRAVE_REDIRECT,
            flags = 0x80 | 0x100 | 0x200,
            mz = c::LOCATION_MZONE,
            grave = c::LOCATION_GRAVE,
            removed = c::LOCATION_REMOVED,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
        ];
        let (_, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{sent}: {:?}", d.error());
    }
}

/// Effect damage that the other player takes instead does not heal the first one; a player who turns damage into LP
/// gains it when the damage is turned to them (Konami Q&A 14686).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_reflected_damage_heals_only_who_would_take_it() {
    for (healing, want) in [("-1", 800_007_000), ("0", 800_007_000), ("1", 800_009_000)] {
        let script = format!(
            "ran = 0
             local function on_player(player, code)
                 local e = Effect.CreateEffect(c0); e:SetType({field}); e:SetCode(code); e:SetProperty(0x800)
                 e:SetTargetRange(1, 0); e:SetValue(1); Duel.RegisterEffect(e, player)
             end
             on_player(0, {reflect})
             if {healing} >= 0 then on_player({healing}, {reverse}) end
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.Damage(0, 1000, {reason})
                     ran = Duel.GetLP(0) * 100000 + Duel.GetLP(1)
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            ignition = c::EFFECT_TYPE_IGNITION,
            reflect = c::EFFECT_REFLECT_DAMAGE,
            reverse = c::EFFECT_REVERSE_DAMAGE,
            mz = c::LOCATION_MZONE,
            reason = c::REASON_EFFECT,
        );
        let (_, mut d) = original_run(&[(10, Location::MZONE, 0)], &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{healing}: {:?}", d.error());
    }
}

/// An effect with `EFFECT_FLAG_DELAY` is activated once for two events of one chain, about both monsters; a forced one without
/// the flag twice (Konami Q&A 18253, md A96; 17438 for an optional one, in the Monster Zone or the hand, md A99).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trigger_joins_the_events_of_a_chain() {
    let (must, may) = (c::EFFECT_TYPE_TRIGGER_F, c::EFFECT_TYPE_TRIGGER_O);
    let (mz, hand) = (c::LOCATION_MZONE, c::LOCATION_HAND);
    for (kind, from, delay, first, want) in [
        (must, mz, 0, -1, 101 + 101),
        (must, mz, 0x1_0000, -1, 102),
        (may, mz, 0x1_0000, 1, 102),
        (may, hand, 0x1_0000, 0, 102),
    ] {
        let script = format!(
            "ran = 0
             effect(c3, {trigger}, {code}, {from}, 1, function(e)
                 e:SetProperty({delay}); e:SetOperation(function(_, _, eg) ran = ran + 100 + #eg end)
             end)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SendtoGrave(c1, {reason}); Duel.BreakEffect(); Duel.SendtoGrave(c2, {reason})
                 end)
             end)",
            trigger = c::EFFECT_TYPE_FIELD | kind,
            code = c::EVENT_TO_GRAVE,
            ignition = c::EFFECT_TYPE_IGNITION,
            reason = c::REASON_EFFECT,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
            (
                13,
                if from == mz {
                    Location::MZONE
                } else {
                    Location::HAND
                },
                if from == mz { 3 } else { 0 },
            ),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[5, first, -1, 0, 0, 0]);
        assert_eq!(
            ran(&mut d),
            want,
            "{kind} {from} {delay}: {:?} {log:?}",
            d.error()
        );
    }
}

/// Konami's rulings of md A96: a monster negated by an effect applied to it alone takes that along when it leaves the field as
/// its own cost (23629), one under a continuous negation or one tied to a card (8448) does not; damage is halved once (23511); a card that returns to the
/// hand instead of going to the Graveyard is banished by what banishes the cards returned to the hand (14164).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn rulings_about_lasting_negation_halved_damage_and_redirection() {
    for (kind, tied, want) in [
        (c::EFFECT_TYPE_SINGLE, 0, 6),
        (c::EFFECT_TYPE_SINGLE, 0x0100_0000, 7),
        (c::EFFECT_TYPE_FIELD, 0, 7),
    ] {
        let script = format!(
            "ran = 0
             local function add(card, kind, code, value, more)
                 local e = Effect.CreateEffect(card); e:SetType(kind); e:SetCode(code); e:SetValue(value)
                 if more then more(e) end; card:RegisterEffect(e)
             end
             if {kind} == {single} then add(c1, {single}, {disable}, 0, function(e) e:SetProperty({tied}) end)
             else add(c2, {field}, {disable}, 0, function(e)
                 e:SetRange({mz}); e:SetTargetRange({mz}, 0); e:SetTarget(function(_, c) return c == c1 end) end) end
             add(c3, {single}, {to_grave}, {hand})
             add(c2, {field}, {to_hand}, {removed}, function(e)
                 e:SetRange({mz}); e:SetTargetRange({mz}, 0) end)
             for _ = 1, 2 do add(c0, {field}, {change}, function(e, re, val) return val // 2 end, function(e)
                 e:SetProperty({player_target}); e:SetRange({mz}); e:SetTargetRange(0, 1) end) end
             add(c4, {single}, {permit} + 1, {mz}); add(c4, {single}, {disable}, 0)
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCost(function(e, tp, eg, ep, ev, re, r, rp, chk)
                     if chk == 0 then return true end
                     Duel.SendtoGrave(c1, {cost}) end)
                 e:SetOperation(function() ran = ran | 1 end)
             end)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetOperation(function()
                     if not c4:IsCanAddCounter(1, 1) and c4:IsCanAddCounter(1, 0) then ran = ran | 8 end
                     if Duel.Damage(1, 1000, {effect}) == 500 then ran = ran | 2 end
                     Duel.SendtoGrave(c3, {effect})
                     if c3:IsLocation({removed}) then ran = ran | 4 end
                 end)
             end)",
            single = c::EFFECT_TYPE_SINGLE,
            field = c::EFFECT_TYPE_FIELD,
            disable = c::EFFECT_DISABLE,
            mz = c::LOCATION_MZONE,
            to_grave = c::EFFECT_TO_GRAVE_REDIRECT,
            to_hand = c::EFFECT_TO_HAND_REDIRECT,
            hand = c::LOCATION_HAND,
            removed = c::LOCATION_REMOVED,
            change = c::EFFECT_CHANGE_DAMAGE,
            permit = c::EFFECT_COUNTER_PERMIT,
            player_target = crate::effect_logic::flag::PLAYER_TARGET,
            ignition = c::EFFECT_TYPE_IGNITION,
            cost = c::REASON_COST,
            effect = c::REASON_EFFECT,
        );
        let cards: Vec<_> = (0..5).map(|i| (10 + i, Location::MZONE, i)).collect();
        let (log, mut d) = original_run(&cards, &script, "", &[0x1_0005, 5]);
        assert_eq!(of_kinds(&log, &[c::MSG_CHAINING]).len(), 2, "{kind}");
        assert_eq!(ran(&mut d), want, "{kind}: {:?}", d.error());
    }
}

/// What an effect applies to the monster it Special Summons is part of the Summon: a monster unaffected by effects has it too, until
/// "then" (Konami Q&A 24308, md A97).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_monster_is_summoned_with_the_restrictions_of_the_effect() {
    let script = format!(
        "ran = 0
         local i = Effect.CreateEffect(c1); i:SetType({single}); i:SetCode({immune}); i:SetProperty({range}); i:SetRange({mz})
         i:SetValue(function(e, te) return te:GetOwner() ~= c1 end); c1:RegisterEffect(i)
         effect(c0, {ignition}, 0, {mz}, 1, function(e)
             e:SetOperation(function()
                 local function on(code)
                     local n = Effect.CreateEffect(c0); n:SetType({single}); n:SetCode(code); n:SetValue(1)
                     n:SetReset({reset}); c1:RegisterEffect(n)
                 end
                 Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack})
                 on({direct})
                 if c1:IsHasEffect({direct}) then ran = ran | 1 end
                 Duel.BreakEffect()
                 on({indestructible})
                 if not c1:IsHasEffect({indestructible}) then ran = ran | 2 end
             end)
         end)",
        single = c::EFFECT_TYPE_SINGLE,
        immune = c::EFFECT_IMMUNE_EFFECT,
        range = crate::chain::eflag::SINGLE_RANGE,
        mz = c::LOCATION_MZONE,
        ignition = c::EFFECT_TYPE_IGNITION,
        reset = c::RESET_EVENT | 0x1fe_0000,
        attack = c::POS_FACEUP_ATTACK,
        direct = c::EFFECT_CANNOT_DIRECT_ATTACK,
        indestructible = c::EFFECT_INDESTRUCTABLE_EFFECT,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::GRAVE, 0)];
    let (log, mut d) = original_run(&cards, &script, "", &[5, 0]);
    assert_eq!(ran(&mut d), 3, "{:?} {log:?}", d.error());
}

/// "When this card is flipped face-up" of a monster that is no Flip monster is activated in the Monster Zone: not when the
/// monster left it in the same chain (Konami Q&A 18900, md A98).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_flipped_monster_that_left_has_no_effect_about_it() {
    let flip = c::EFFECT_TYPE_FLIP;
    for (kind, leaves, want) in [(0, false, 1), (0, true, 0), (flip, true, 1)] {
        let script = format!(
            "ran = 0
             effect(c1, {kind}, {code}, nil, 1, function(e) e:SetOperation(function() ran = ran + 1 end) end)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.ChangePosition(c1, {up})
                     if {leaves} then Duel.BreakEffect(); Duel.SendtoGrave(c1, {reason}) end
                 end)
             end)",
            kind = kind | c::EFFECT_TYPE_SINGLE | c::EFFECT_TYPE_TRIGGER_F,
            code = c::EVENT_FLIP,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            up = c::POS_FACEUP_ATTACK,
            reason = c::REASON_EFFECT,
        );
        let cards = [(10, Location::MZONE, 0), (HIDDEN, Location::MZONE, 1)];
        let (_, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{kind} {leaves}: {:?}", d.error());
    }
}

/// A Trap that Summons itself as a monster from the GY was no monster there (Konami Q&A 18430, md A98).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trap_in_the_gy_is_no_monster_summoned_from_the_gy() {
    for (code, want) in [(11, 11), (TRAP, 20)] {
        let script = format!(
            "ran = 0
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     if c1:IsType({trap}) then c1:AddMonsterAttribute({normal}) end
                     Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack})
                     ran = c1:IsLocation({mz}) and (c1:IsSummonLocation({grave}) and 10 or 20) or 0
                     if c1:GetSummonLocation() == {grave} then ran = ran + 1 end
                 end)
             end)",
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            trap = c::TYPE_TRAP,
            normal = c::TYPE_NORMAL | c::TYPE_TRAP,
            attack = c::POS_FACEUP_ATTACK,
            grave = c::LOCATION_GRAVE,
        );
        let cards = [(10, Location::MZONE, 0), (code, Location::GRAVE, 0)];
        let (_, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{code}: {:?}", d.error());
    }
}

/// A player who cannot Set Spells/Traps cannot turn a monster face-down that is also a Trap (Konami Q&A 17852), but one that is
/// not treated as a Trap they can (17851) (md A99).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trap_monster_is_not_turned_down_by_a_player_who_cannot_set_traps() {
    let both = c::TYPE_NORMAL | c::TYPE_TRAP;
    for (kind, barred, want) in [(both, false, 1), (both, true, 2), (c::TYPE_NORMAL, true, 1)] {
        let script = format!(
            "ran = 0
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     c1:AddMonsterAttribute({kind})
                     Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack})
                     if {barred} then
                         local e1 = Effect.CreateEffect(c0)
                         e1:SetType({field}); e1:SetProperty({player}); e1:SetCode({sset}); e1:SetTargetRange(1, 0)
                         Duel.RegisterEffect(e1, 0)
                     end
                     ran = c1:IsLocation({mz}) and (c1:IsCanTurnSet() and 1 or 2) or 0
                 end)
             end)",
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            attack = c::POS_FACEUP_ATTACK,
            field = c::EFFECT_TYPE_FIELD,
            player = 0x800, // EFFECT_FLAG_PLAYER_TARGET
            sset = c::EFFECT_CANNOT_SSET,
        );
        let cards = [(10, Location::MZONE, 0), (TRAP, Location::GRAVE, 0)];
        let (_, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{kind} {barred}: {:?}", d.error());
    }
}

/// An effect that ends the Main Phase is the last thing that happened: a "when" effect misses its timing (Konami Q&A 16680), an
/// "if" effect and a forced one are activated in the next phase (16682) (md A99).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn triggers_wait_for_the_phase_after_an_ended_main_phase() {
    let (must, may) = (c::EFFECT_TYPE_TRIGGER_F, c::EFFECT_TYPE_TRIGGER_O);
    let (main, end) = (c::PHASE_MAIN1, c::PHASE_END);
    for (kind, delay, ends, want) in [
        (may, 0x1_0000, false, main),
        (may, 0x1_0000, true, end),
        (must, 0, true, end),
        (may, 0, false, main),
        (may, 0, true, 0),
    ] {
        let script = format!(
            "ran = 0
             effect(c2, {trigger}, {code}, {mz}, 1, function(e)
                 e:SetProperty({delay}); e:SetOperation(function() ran = ran + Duel.GetCurrentPhase() end)
             end)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SendtoGrave(c1, {reason})
                     if {ends} then Duel.SkipPhase(0, {main}, {reset}, 1) end
                 end)
             end)",
            trigger = c::EFFECT_TYPE_FIELD | kind,
            code = c::EVENT_TO_GRAVE,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            reason = c::REASON_EFFECT,
            reset = c::RESET_PHASE | c::PHASE_END,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
        ];
        let first = if kind == must { -1 } else { 1 };
        let (log, mut d) = original_run(&cards, &script, "", &[5, first, -1, -1]);
        assert_eq!(
            ran(&mut d),
            want as i64,
            "{kind} {delay} {ends}: {:?} {log:?}",
            d.error()
        );
    }
}

/// The effect of a Trap Monster is a monster's: a player who cannot activate Trap effects can activate it (Konami Q&A 16130, md A99).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_effect_of_a_trap_monster_is_no_trap_effect() {
    for (barred, want) in [(c::TYPE_TRAP, 1), (c::TYPE_MONSTER, 0)] {
        let script = format!(
            "ran = 0
             effect(c1, {ignition}, 0, {mz}, 1, function(e) e:SetOperation(function() ran = 1 end); e:SetCountLimit(1) end)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     c1:AddMonsterAttribute({both})
                     Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack})
                     local e1 = Effect.CreateEffect(c0)
                     e1:SetType({field}); e1:SetProperty(0x800); e1:SetCode({code}); e1:SetTargetRange(1, 0)
                     e1:SetValue(function(_, re) return re:IsActiveType({barred}) end)
                     Duel.RegisterEffect(e1, 0)
                 end)
             end)",
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            both = c::TYPE_EFFECT | c::TYPE_TRAP,
            attack = c::POS_FACEUP_ATTACK,
            field = c::EFFECT_TYPE_FIELD,
            code = c::EFFECT_CANNOT_ACTIVATE,
        );
        let cards = [(10, Location::MZONE, 0), (TRAP, Location::GRAVE, 0)];
        // the first effect, then the only one offered, if any (else the turn ends)
        let (log, mut d) = original_run(&cards, &script, "", &[5, if want == 1 { 5 } else { 7 }]);
        assert_eq!(ran(&mut d), want, "{barred}: {:?} {log:?}", d.error());
    }
}

/// An "if" effect of a Set Continuous Trap is used with the activation of the card after a chain, about all that happened in it
/// (Konami Q&A 15763, md A99); a "when" effect only about the last thing.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_set_continuous_trap_answers_what_happened_in_the_chain() {
    for (delay, want) in [(0x1_0000, 102), (0, 101)] {
        let script = format!(
            "ran = 0
             local a = Effect.CreateEffect(c0); a:SetType({activate}); a:SetCode({free}); c0:RegisterEffect(a)
             effect(c0, {trigger}, {code}, {sz}, 1, function(e)
                 e:SetProperty({delay}); e:SetOperation(function(_, _, eg) ran = ran + 100 + #eg end)
             end)
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SendtoGrave(c2, {reason}); Duel.BreakEffect(); Duel.SendtoGrave(c3, {reason})
                 end)
             end)",
            activate = c::EFFECT_TYPE_ACTIVATE,
            free = c::EVENT_FREE_CHAIN,
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            code = c::EVENT_TO_GRAVE,
            sz = c::LOCATION_SZONE,
            mz = c::LOCATION_MZONE,
            ignition = c::EFFECT_TYPE_IGNITION,
            reason = c::REASON_EFFECT,
        );
        let cards = [
            (LASTING_TRAP, Location::SZONE, 0),
            (11, Location::MZONE, 0),
            (12, Location::MZONE, 1),
            (13, Location::MZONE, 2),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[-1, -1, 5, -1, 0, 1]);
        assert_eq!(ran(&mut d), want, "{delay}: {:?} {log:?}", d.error());
    }
}

/// "If you Special Summon ..., you can ... this card from your hand" is also used by a card that came to the hand later in the
/// same chain (Konami Q&A 13280).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_card_added_to_the_hand_later_in_the_chain_answers_the_summon() {
    for (added, want) in [(true, 1), (false, 0)] {
        let script = format!(
            "ran = 0
             effect(c0, {trigger}, {code}, {hand}, 1, function(e)
                 e:SetProperty({delay}); e:SetOperation(function() ran = ran + 1 end)
             end)
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SpecialSummon(c2, 0, 0, 0, true, true, {attack})
                     Duel.BreakEffect()
                     if {added} then Duel.SendtoHand(c0, nil, {reason}) end
                 end)
             end)",
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
            code = c::EVENT_SPSUMMON_SUCCESS,
            hand = c::LOCATION_HAND,
            delay = 0x1_0000,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            attack = c::POS_FACEUP_ATTACK,
            reason = c::REASON_EFFECT,
        );
        let cards = [
            (10, Location::DECK, 0),
            (11, Location::MZONE, 0),
            (12, Location::GRAVE, 0),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[5, if added { 0 } else { 7 }]);
        assert_eq!(ran(&mut d), want, "{added}: {:?} {log:?}", d.error());
    }
}

/// A protection given by a card stops while the monster is unaffected by that card (Konami Q&A 11947, 12261), and is back when
/// that is over.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_protection_stops_while_the_monster_is_unaffected_by_its_card() {
    let script = format!(
        "ran = 0
         effect(c1, {ignition}, 0, {mz}, 1, function(e)
             e:SetCountLimit(1); e:SetOperation(function()
                 local seen = Effect.CreateEffect(c2); seen:SetType({single}); seen:SetCode(1)
                 local function shown() ran = ran * 10 + (c0:IsImmuneToEffect(seen) and 1 or 2) end
                 local a = Effect.CreateEffect(c1); a:SetType({field}); a:SetCode({immune})
                 a:SetTargetRange({mz}, 0); a:SetTarget(function(_, c) return c == c0 end)
                 a:SetValue(function(_, te) return te:GetOwner() == c2 end)
                 Duel.RegisterEffect(a, 0)
                 Duel.AdjustInstantly(); shown()
                 local b = Effect.CreateEffect(c3); b:SetType({single}); b:SetCode({immune})
                 b:SetValue(function(_, te) return te:GetOwner() == c1 end)
                 c0:RegisterEffect(b)
                 Duel.AdjustInstantly(); shown()
                 b:Reset(); Duel.AdjustInstantly(); shown()
             end)
         end)",
        ignition = c::EFFECT_TYPE_IGNITION,
        mz = c::LOCATION_MZONE,
        single = c::EFFECT_TYPE_SINGLE,
        field = c::EFFECT_TYPE_FIELD,
        immune = c::EFFECT_IMMUNE_EFFECT,
    );
    let cards = [
        (10, Location::MZONE, 0),
        (11, Location::MZONE, 1),
        (12, Location::MZONE, 2),
        (13, Location::MZONE, 3),
    ];
    let (log, mut d) = original_run(&cards, &script, "", &[5]);
    assert_eq!(ran(&mut d), 121, "{:?} {log:?}", d.error());
}

/// Two departures in one chain are one activation of an "if" effect, but two of an effect that counts each of them (Konami Q&A
/// 11846).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn an_effect_can_count_each_event_of_a_chain() {
    for (flag2, want) in [(0, 1), (0x2000_0000, 2)] {
        let script = format!(
            "ran = 0
             effect(c0, {trigger}, {code}, {mz}, 1, function(e)
                 e:SetProperty({delay}, {flag2}); e:SetOperation(function() ran = ran + 1 end)
             end)
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.SendtoGrave(c2, {reason}); Duel.BreakEffect(); Duel.SendtoGrave(c3, {reason})
                 end)
             end)",
            trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F,
            code = c::EVENT_TO_GRAVE,
            delay = 0x1_0000,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
            reason = c::REASON_EFFECT,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
            (13, Location::MZONE, 3),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[5, 0, 0]);
        assert_eq!(ran(&mut d), want, "{flag2}: {:?} {log:?}", d.error());
    }
}

/// An "if" effect whose condition was met answers after the chain wherever the monster is then, also for the player who took
/// control of it (Konami Q&A 11752).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_trigger_moves_to_the_new_controller() {
    let script = format!(
        "ran = 0
         effect(c0, {trigger}, {code}, {mz}, 1, function(e)
             e:SetProperty({delay}); e:SetCondition(function() return c0:IsControler(0) end)
             e:SetOperation(function(_, tp) ran = ran + 1 + tp end)
         end)
         effect(c1, {ignition}, 0, {mz}, 1, function(e)
             e:SetCountLimit(1); e:SetOperation(function() Duel.GetControl(c0, 1) end)
         end)",
        trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_O,
        code = c::EVENT_CHAINING,
        delay = 0x1_0000,
        ignition = c::EFFECT_TYPE_IGNITION,
        mz = c::LOCATION_MZONE,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (log, mut d) = original_run(&cards, &script, "", &[5, 1]);
    assert_eq!(ran(&mut d), 2, "{:?} {log:?}", d.error());
}

/// A coin toss that is redone counts once, with the coins of the second toss (Konami Q&A 11503).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_redone_coin_toss_counts_once() {
    for redo in [false, true] {
        let script = format!(
            "ran = 0
             effect(c0, {continuous}, {tossed}, {mz}, 1, function(e)
                 e:SetOperation(function(_, _, _, _, ev) ran = ran * 100 + (ev & 0xff) end)
             end)
             effect(c2, {continuous}, {window}, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetCondition(function() return {redo} end)
                 e:SetOperation(function(_, tp, _, _, ev) Duel.TossCoin(tp, ev) end)
             end)
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function(_, tp) Duel.TossCoin(tp, 3) end)
             end)",
            continuous = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
            tossed = c::EVENT_TOSS_COIN,
            window = c::EVENT_TOSS_COIN_NEGATE,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (11, Location::MZONE, 1),
            (12, Location::MZONE, 2),
        ];
        let (log, mut d) = original_run(&cards, &script, "", &[5]);
        let tosses = of_kinds(&log, &[c::MSG_TOSS_COIN]).len();
        assert_eq!(
            (tosses, ran(&mut d)),
            (1 + usize::from(redo), 3),
            "{redo}: {:?}",
            d.error()
        );
    }
}

/// Once an effect ended the Battle Phase, the attacker is no attacking monster for the earlier links of the chain (Konami Q&A
/// 9332).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn ending_the_battle_phase_ends_the_attack_within_the_chain() {
    let card = |owner, code, location, sequence, position| NewCard {
        team: owner,
        duelist: 0,
        controller: owner,
        code,
        location,
        sequence,
        position,
    };
    let (one, two) = (Player::One, Player::Two);
    let mut b = Duel::builder(Data)
        .seed([1, 2, 3, 4])
        .flags(c::DUEL_MD_CHAIN_EFFECT | c::DUEL_ATTACK_FIRST_TURN)
        .card(card(one, 1, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 2, Location::MZONE, 0, Position::FACEUP_ATTACK))
        .card(card(two, 5, Location::GRAVE, 0, Position::FACEUP_ATTACK));
    for (player, s) in (0..8).flat_map(|s| [(one, s), (two, s)]) {
        b = b.card(card(
            player,
            3,
            Location::DECK,
            s,
            Position::FACEDOWN_DEFENSE,
        ));
    }
    let mut d = b.build().unwrap();
    let h = d.cards[2].lua.clone();
    d.lua_mut().set_global_object("c2", &h);
    let script = format!(
        "ran = 0; seen = 0
         for i = 1, 2 do
             local e = Effect.CreateEffect(c2); e:SetType({trigger}); e:SetCode({attack}); e:SetRange({grave})
             e:SetOperation(function()
                 seen = seen + 1
                 if seen == 1 then Duel.SkipPhase(0, {battle}, {reset}, 1)
                 elseif Duel.GetAttacker():IsStatus({canceled}) then ran = 1 else ran = 50 + seen end
             end)
             c2:RegisterEffect(e)
         end",
        trigger = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_TRIGGER_F,
        attack = c::EVENT_ATTACK_ANNOUNCE,
        grave = c::LOCATION_GRAVE,
        battle = c::PHASE_BATTLE,
        reset = c::RESET_PHASE | c::PHASE_BATTLE_STEP,
        canceled = c::STATUS_ATTACK_CANCELED,
    );
    assert!(d.load_script("=t", script.as_bytes()), "{:?}", d.error());
    d.start();
    let mut log = Vec::new();
    for _ in 0..200 {
        let status = d.process();
        let mut last = 0;
        for f in crate::wire::frames(&d.take_messages()).unwrap() {
            last = u64::from(f[0]);
            log.push(last);
        }
        if status == crate::Status::Awaiting {
            let answer: i32 = match last {
                c::MSG_SELECT_BATTLECMD if log.contains(&c::MSG_ATTACK) => break,
                c::MSG_SELECT_CARD => {
                    d.respond(&[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                    continue;
                }
                c::MSG_SELECT_IDLECMD => 6,
                c::MSG_SELECT_BATTLECMD => 1,
                c::MSG_SELECT_CHAIN => 0,
                _ => -1,
            };
            d.respond(&answer.to_le_bytes());
        }
    }
    assert!(!log.contains(&c::MSG_BATTLE), "{log:?}");
    assert_eq!(ran(&mut d), 1, "{:?}", d.error());
}

/// A negated Trap Monster that is Set back before its effect resolves stays negated (Konami Q&A 24426); an ordinary monster
/// turned face-down does not.
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_negated_trap_monster_that_is_set_back_stays_negated() {
    for (trap, want) in [(false, 1), (true, 0)] {
        let script = format!(
            "ran = 0
             if {trap} then
                 local t = Effect.CreateEffect(c1); t:SetType({single}); t:SetCode({add_type}); t:SetValue({monster}); t:SetProperty(0x400)
                 t:SetReset({reset}); c1:RegisterEffect(t)
             end
             effect(c1, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function() ran = ran + 1 end)
             end)
             effect(c0, {quick}, {chaining}, {mz}, 1, function(e)
                 e:SetCondition(function(_, _, _, _, _, re) return re:GetHandler() == c1 end)
                 e:SetOperation(function()
                     for _, code in ipairs({{{disable}, {disable_effect}}}) do
                         local n = Effect.CreateEffect(c0); n:SetType({single}); n:SetCode(code)
                         n:SetReset({reset}); c1:RegisterEffect(n)
                     end
                     Duel.AdjustInstantly(c1); Duel.ChangePosition(c1, {down})
                     if not c1:IsFacedown() or c1:IsLocation({sz}) ~= {trap} then ran = 50 end
                 end)
             end)",
            single = c::EFFECT_TYPE_SINGLE,
            add_type = c::EFFECT_ADD_TYPE,
            monster = c::TYPE_TRAPMONSTER,
            reset = c::RESET_EVENT | 0x1fe_0000,
            ignition = c::EFFECT_TYPE_IGNITION,
            quick = c::EFFECT_TYPE_QUICK_F,
            chaining = c::EVENT_CHAINING,
            disable = c::EFFECT_DISABLE,
            disable_effect = c::EFFECT_DISABLE_EFFECT,
            mz = c::LOCATION_MZONE,
            sz = c::LOCATION_SZONE,
            down = c::POS_FACEDOWN_DEFENSE,
        );
        let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
        let (log, mut d) = original_run(&cards, &script, "", &[5]);
        assert_eq!(ran(&mut d), want, "{trap}: {:?} {log:?}", d.error());
    }
}

/// A victory by cards in the hand comes before an effect that would destroy the drawn card (Konami Q&A 11350).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_victory_comes_before_the_other_waiting_effects() {
    let script = format!(
        "ran = 0
         effect(c0, {continuous}, {draw}, {mz}, 1, function(e)
             e:SetProperty({delay}); e:SetOperation(function() ran = ran * 10 + 1 end)
         end)
         effect(c1, {continuous}, {to_hand}, {mz}, 1, function(e)
             e:SetProperty({delay}, {wins}); e:SetOperation(function() ran = ran * 10 + 2 end)
         end)
         effect(c0, {ignition}, 0, {mz}, 1, function(e)
             e:SetCountLimit(1); e:SetOperation(function() Duel.Draw(0, 1, {effect}) end)
         end)",
        continuous = c::EFFECT_TYPE_FIELD | c::EFFECT_TYPE_CONTINUOUS,
        draw = c::EVENT_DRAW,
        to_hand = c::EVENT_TO_HAND,
        delay = 0x1_0000,
        wins = crate::chain::eflag::FLAG2_MD_FIRST,
        ignition = c::EFFECT_TYPE_IGNITION,
        effect = c::REASON_EFFECT,
        mz = c::LOCATION_MZONE,
    );
    let cards = [(10, Location::MZONE, 0), (11, Location::MZONE, 1)];
    let (log, mut d) = original_run(&cards, &script, "", &[5]);
    // in the chain, then by the normal draw of the next turn
    assert_eq!(ran(&mut d), 2121, "{:?} {log:?}", d.error());
}

/// Cards destroyed together: one that may be placed in the Spell & Trap Zone takes a zone freed by the others (Konami Q&A
/// 23404). A card destroyed "and banished" is banished in spite of its own "cards cannot be banished" (13944).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn what_a_destruction_frees_or_ends_counts_for_it() {
    for (own, want) in [(true, c::LOCATION_REMOVED), (false, c::LOCATION_GRAVE)] {
        let script = format!(
            "ran = 0
             local w = Effect.CreateEffect(c2); w:SetType({field}); w:SetCode({cannot_remove}); w:SetRange({mz})
             w:SetProperty({player_target}); w:SetTargetRange(1, 1); c2:RegisterEffect(w)
             local r = Effect.CreateEffect(c1); r:SetType({single}); r:SetCode({redirect}); r:SetProperty({no_disable})
             r:SetOperation(function() end); c1:RegisterEffect(r)
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.Destroy({own} and c2 or c3, {effect}, {removed})
                     ran = ({own} and c2 or c3):GetLocation()
                     Duel.Destroy(Duel.GetFieldGroup(0, {sz}, 0) + c1, {effect})
                     if c1:IsLocation({sz}) then ran = ran + 1000 end
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            single = c::EFFECT_TYPE_SINGLE,
            cannot_remove = c::EFFECT_CANNOT_REMOVE,
            player_target = crate::effect_logic::flag::PLAYER_TARGET,
            redirect = c::EFFECT_TO_GRAVE_REDIRECT_CB,
            no_disable = 0x400,
            ignition = c::EFFECT_TYPE_IGNITION,
            effect = c::REASON_EFFECT,
            removed = c::LOCATION_REMOVED,
            mz = c::LOCATION_MZONE,
            sz = c::LOCATION_SZONE,
        );
        let mut cards: Vec<_> = (0..4).map(|i| (10 + i, Location::MZONE, i)).collect();
        cards.extend((0..5).map(|i| (20 + i, Location::SZONE, i)));
        let (log, mut d) = original_run(&cards, &script, "", &[5, 1]);
        assert_eq!(
            ran(&mut d),
            1000 + i64::try_from(want).unwrap(),
            "{own}: {:?} {log:?}",
            d.error()
        );
    }
}

/// Of two monsters that negate each other the one that came to the other side last is negated (Konami Q&A 9049).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn the_older_of_two_negations_goes_on() {
    for moved in [1, 2] {
        let script = format!(
            "for _, c in ipairs({{c1, c2}}) do
                 local n = Effect.CreateEffect(c); n:SetType({field}); n:SetCode({disable}); n:SetRange({mz})
                 n:SetTargetRange(0, {mz}); c:RegisterEffect(n)
             end
             effect(c0, {ignition}, 0, {mz}, 1, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     Duel.GetControl(c{moved}, 1)
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            disable = c::EFFECT_DISABLE,
            ignition = c::EFFECT_TYPE_IGNITION,
            mz = c::LOCATION_MZONE,
        );
        let cards: Vec<_> = (0..3).map(|i| (10 + i, Location::MZONE, i)).collect();
        let (log, d) = original_run(&cards, &script, "", &[5]);
        let negated: Vec<usize> = (0..3)
            .filter(|&i| u64::from(d.cards[i].status) & c::STATUS_DISABLED != 0)
            .collect();
        assert_eq!(negated, [moved], "{:?} {log:?}", d.error());
    }
}

/// A protection for monsters with a name does not save one that has the name by its own effect from a negation that was there
/// first (Konami Q&A 21071).
#[test]
#[cfg_attr(
    miri,
    ignore = "creates a Lua state: Miri cannot execute the C Lua library"
)]
fn a_name_by_the_own_effect_gives_no_protection_from_an_older_negation() {
    for (code, want) in [(IMMUNE, 1 | 4), (11, 2 | 4)] {
        let script = format!(
            "ran = 0
             local function negate()
                 local n = Effect.CreateEffect(c0); n:SetType({field}); n:SetCode({disable})
                 n:SetTargetRange({mz}, 0); n:SetTarget(function(e, c) return c == c1 end); Duel.RegisterEffect(n, 0)
                 return n
             end
             local p = Effect.CreateEffect(c2); p:SetType({field}); p:SetCode({immune}); p:SetRange({mz})
             p:SetTargetRange({mz}, 0); p:SetTarget(function(e, c) return c:IsCode(777) or c:IsOriginalCode(11) end)
             p:SetValue(function(e, te) return te:GetOwner() == c0 end); c2:RegisterEffect(p)
             effect(c0, {ignition}, 0, {mz}, 9, function(e)
                 e:SetCountLimit(1); e:SetOperation(function()
                     local n = negate()
                     Duel.SpecialSummon(c1, 0, 0, 0, true, true, {attack}, 4); Duel.AdjustInstantly(c1)
                     negate():Reset(); Duel.AdjustInstantly(c1) -- judged once more
                     ran = ran | (c1:IsDisabled() and 1 or 2)
                     n:Reset(); Duel.AdjustInstantly(c1); negate(); Duel.AdjustInstantly(c1)
                     if not c1:IsDisabled() then ran = ran | 4 end
                 end)
             end)",
            field = c::EFFECT_TYPE_FIELD,
            disable = c::EFFECT_DISABLE,
            immune = c::EFFECT_IMMUNE_EFFECT,
            ignition = c::EFFECT_TYPE_IGNITION,
            attack = c::POS_FACEUP_ATTACK,
            mz = c::LOCATION_MZONE,
        );
        let own = format!(
            "c{IMMUNE} = c{IMMUNE} or {{}}
             function c{IMMUNE}.initial_effect(c)
                 local e = Effect.CreateEffect(c); e:SetType({single}); e:SetCode({change}); e:SetProperty({range})
                 e:SetRange({mz}); e:SetValue(777); c:RegisterEffect(e)
             end",
            single = c::EFFECT_TYPE_SINGLE,
            change = c::EFFECT_CHANGE_CODE,
            range = crate::chain::eflag::SINGLE_RANGE,
            mz = c::LOCATION_MZONE,
        );
        let cards = [
            (10, Location::MZONE, 0),
            (code, Location::GRAVE, 0),
            (12, Location::MZONE, 1),
        ];
        let (log, mut d) = original_run(&cards, &script, &own, &[5]);
        assert_eq!(ran(&mut d), want, "{code}: {:?} {log:?}", d.error());
    }
}

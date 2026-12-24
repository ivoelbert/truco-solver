//! The 40-card Spanish deck, truco strength and envido scoring.
use std::fmt;
use std::str::FromStr;

/// A card, encoded as `suit * 10 + rank index`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Card(pub u8);

const NUMBERS: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12];
/// Suit letters: espadas (swords), bastos (clubs), oros (coins), copas (cups).
const SUITS: [char; 4] = ['e', 'b', 'o', 'c'];

pub type Hand = [Card; 3];

impl Card {
    pub fn suit(self) -> u8 {
        self.0 / 10
    }

    pub fn number(self) -> u8 {
        NUMBERS[(self.0 % 10) as usize]
    }

    /// Trick-taking strength, 0 (the 4s) to 13 (ace of swords).
    /// Equal strength means parda.
    pub fn strength(self) -> u8 {
        match (self.number(), SUITS[self.suit() as usize]) {
            (1, 'e') => 13,
            (1, 'b') => 12,
            (7, 'e') => 11,
            (7, 'o') => 10,
            (3, _) => 9,
            (2, _) => 8,
            (1, _) => 7,
            (12, _) => 6,
            (11, _) => 5,
            (10, _) => 4,
            (7, _) => 3,
            (6, _) => 2,
            (5, _) => 1,
            _ => 0,
        }
    }

    /// Envido value: face cards count 0.
    pub fn envido_value(self) -> u8 {
        match self.number() {
            n if n >= 10 => 0,
            n => n,
        }
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{}", self.number(), SUITS[self.suit() as usize])
    }
}

impl FromStr for Card {
    type Err = String;
    /// Parses `1e`, `7o`, `12c`...
    fn from_str(s: &str) -> Result<Self, String> {
        full_deck()
            .into_iter()
            .find(|c| c.to_string() == s)
            .ok_or_else(|| format!("unknown card '{s}', expected something like 1e, 7o or 12c"))
    }
}

pub fn full_deck() -> Vec<Card> {
    (0..40).map(Card).collect()
}

/// Parses space-separated cards.
pub fn parse_cards(s: &str) -> Result<Vec<Card>, String> {
    s.split_whitespace().map(str::parse).collect()
}

/// Best envido score of a three-card hand. Three of a suit use the best two.
pub fn envido_score(hand: &Hand) -> u8 {
    let mut best = hand.iter().map(|c| c.envido_value()).max().unwrap();
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        if hand[i].suit() == hand[j].suit() {
            best = best.max(20 + hand[i].envido_value() + hand[j].envido_value());
        }
    }
    best
}

/// All three-card hands from `deck`, each in deck order.
pub fn all_hands(deck: &[Card]) -> Vec<Hand> {
    let mut out = Vec::new();
    for i in 0..deck.len() {
        for j in i + 1..deck.len() {
            for k in j + 1..deck.len() {
                out.push([deck[i], deck[j], deck[k]]);
            }
        }
    }
    out
}

pub fn disjoint(a: &Hand, b: &Hand) -> bool {
    a.iter().all(|c| !b.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand(s: &str) -> Hand {
        parse_cards(s).unwrap().try_into().unwrap()
    }

    #[test]
    fn card_order_matches_the_rules() {
        let order = [
            "4e 4b 4o 4c",
            "5e 5b 5o 5c",
            "6e 6b 6o 6c",
            "7b 7c",
            "10e 10b 10o 10c",
            "11e 11b 11o 11c",
            "12e 12b 12o 12c",
            "1o 1c",
            "2e 2b 2o 2c",
            "3e 3b 3o 3c",
            "7o",
            "7e",
            "1b",
            "1e",
        ];
        let mut seen = 0;
        for (strength, group) in order.iter().enumerate() {
            for c in parse_cards(group).unwrap() {
                assert_eq!(c.strength() as usize, strength, "{c}");
                seen += 1;
            }
        }
        assert_eq!(seen, 40);
    }

    #[test]
    fn envido_scores() {
        assert_eq!(envido_score(&hand("7c 6c 1e")), 33);
        assert_eq!(envido_score(&hand("5o 12o 7e")), 25);
        assert_eq!(envido_score(&hand("10b 11b 7e")), 20);
        assert_eq!(envido_score(&hand("4b 5b 6b")), 31);
        assert_eq!(envido_score(&hand("7e 6b 5o")), 7);
        assert_eq!(envido_score(&hand("10e 11b 12o")), 0);
    }

    #[test]
    fn there_are_9880_hands() {
        assert_eq!(all_hands(&full_deck()).len(), 9880);
    }
}

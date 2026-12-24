//! The envido betting sequence, shared by the full engine and the envido-only game.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Call {
    Envido,
    Real,
    Falta,
}

/// Calls made so far. Plain envido may be repeated once:
/// envido, envido, real envido, falta envido is the longest sequence.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Bets {
    plain: u8,
    real: bool,
    falta: bool,
    /// What a refusal of the latest call costs.
    refused: u8,
}

impl Bets {
    pub fn any(&self) -> bool {
        self.plain > 0 || self.real || self.falta
    }

    pub fn can(&self, call: Call) -> bool {
        match call {
            Call::Envido => self.plain < 2 && !self.real && !self.falta,
            Call::Real => !self.real && !self.falta,
            Call::Falta => !self.falta,
        }
    }

    pub fn legal(self) -> impl Iterator<Item = Call> {
        [Call::Envido, Call::Real, Call::Falta]
            .into_iter()
            .filter(move |&c| self.can(c))
    }

    fn total_before_falta(&self) -> u8 {
        2 * self.plain + 3 * self.real as u8
    }

    pub fn call(mut self, call: Call) -> Self {
        debug_assert!(self.can(call));
        self.refused = self.total_before_falta().max(1);
        match call {
            Call::Envido => self.plain += 1,
            Call::Real => self.real = true,
            Call::Falta => self.falta = true,
        }
        self
    }

    pub fn refused_points(&self) -> u8 {
        self.refused
    }

    /// `falta` is what the leading player needs to finish the match.
    pub fn accepted_points(&self, falta: u8) -> u8 {
        if self.falta {
            falta
        } else {
            self.total_before_falta()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Bets, Call::*};

    #[test]
    fn bet_values() {
        // (calls, accepted, refused) with a falta worth 30
        let table: &[(&[super::Call], u8, u8)] = &[
            (&[Envido], 2, 1),
            (&[Real], 3, 1),
            (&[Falta], 30, 1),
            (&[Envido, Envido], 4, 2),
            (&[Envido, Real], 5, 2),
            (&[Envido, Falta], 30, 2),
            (&[Real, Falta], 30, 3),
            (&[Envido, Envido, Real], 7, 4),
            (&[Envido, Envido, Falta], 30, 4),
            (&[Envido, Real, Falta], 30, 5),
            (&[Envido, Envido, Real, Falta], 30, 7),
        ];
        for (calls, accepted, refused) in table {
            let bets = calls.iter().fold(Bets::default(), |b, &c| b.call(c));
            assert_eq!(bets.accepted_points(30), *accepted, "{calls:?}");
            assert_eq!(bets.refused_points(), *refused, "{calls:?}");
        }
    }

    #[test]
    fn raises_only_go_up() {
        let b = Bets::default().call(Envido).call(Envido);
        assert!(!b.can(Envido) && b.can(Real) && b.can(Falta));
        let b = b.call(Real);
        assert!(!b.can(Envido) && !b.can(Real) && b.can(Falta));
        assert_eq!(b.call(Falta).legal().count(), 0);
    }
}

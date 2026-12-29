use crate::files::numbers;
use crate::timer::Place;

pub const CUT_OFF: &str = "The last digit of the clock is cut off or covered in that recording, so its times could be wrong. Show the whole game in OBS, then record again.";
const LAST_DIGITS: usize = 5;
const ENOUGH: u32 = 100;
const PLENTY: u32 = 200;
const MOST_KEPT: u32 = 6000;
const LEAST_SHARE: u32 = 10;
const MISSING_SHARE: u32 = 50;
const STEPS: [u32; 3] = [0, 2, 4];
const LONGEST_BACK: u32 = 10;
const ODD_STEPS: u32 = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Proof {
    pub digits: [u32; LAST_DIGITS],
    pub steps: u32,
    pub wrong: u32,
}

impl Proof {
    pub fn write(&self) -> String {
        let counts = self.digits.into_iter().chain([self.steps, self.wrong]);
        counts.map(|count| count.to_string()).collect::<Vec<_>>().join(",")
    }

    pub fn parse(text: &str) -> Option<Self> {
        let [zeros, twos, fours, sixes, eights, steps, wrong] = numbers(text)?;
        Some(Self { digits: [zeros, twos, fours, sixes, eights], steps, wrong })
    }

    pub fn add(&mut self, before: Option<u32>, value: u32) {
        let Some(before) = before else { return };
        if value + LONGEST_BACK < before || value > before + 100 {
            return;
        }
        self.steps += 1;
        let is_right = value.is_multiple_of(2) && value.checked_sub(before).is_some_and(|step| STEPS.contains(&step));
        self.wrong += u32::from(!is_right);
        if value != before {
            self.digits[(value % 10 / 2) as usize] += 1;
        }
        if self.steps > MOST_KEPT {
            self.steps /= 2;
            self.wrong /= 2;
            self.digits = self.digits.map(|count| count / 2);
        }
    }

    pub fn join(&mut self, other: &Self) {
        self.steps += other.steps;
        self.wrong += other.wrong;
        for (count, more) in self.digits.iter_mut().zip(other.digits) {
            *count += more;
        }
    }

    fn seen(&self) -> u32 {
        self.digits.iter().sum()
    }

    fn all_digits_have(&self, share: u32) -> bool {
        self.digits.iter().all(|count| count * share >= self.seen())
    }

    pub fn is_right(&self) -> bool {
        self.seen() >= ENOUGH && self.all_digits_have(LEAST_SHARE) && self.wrong * ODD_STEPS <= self.steps
    }

    pub fn is_wrong(&self) -> bool {
        self.seen() >= PLENTY && !self.all_digits_have(MISSING_SHARE)
    }

    pub fn is_enough_for(&self, place: &Place) -> bool {
        if place.is_cut() { self.is_right() } else { !self.is_wrong() }
    }

    pub fn is_undecided(&self) -> bool {
        self.seen() < PLENTY
    }
}

#[cfg(test)]
mod tests {
    use super::Proof;

    fn proof(read: impl Fn(u32) -> u32) -> Proof {
        let mut proof = Proof::default();
        for time in (2..1000).step_by(2) {
            proof.add(Some(read(time - 2)), read(time));
        }
        proof
    }

    #[test]
    fn only_a_clock_that_counts_right_is_believed() {
        assert!(proof(|time| time).is_right() && !proof(|time| time).is_wrong());
        assert!(!Proof::default().is_right() && !Proof::default().is_wrong());
        let eight_as_six = proof(|time| if time % 10 == 8 { time - 2 } else { time });
        assert!(!eight_as_six.is_right() && eight_as_six.is_wrong());
        let swapped = proof(|time| match time % 10 {
            6 => time + 2,
            8 => time - 2,
            _ => time,
        });
        assert!(!swapped.is_right());
        let shifted = proof(|time| time / 10 * 10 + (time % 10 + 2) % 10);
        assert!(!shifted.is_right());
    }

    #[test]
    fn slower_recordings_are_believed_too() {
        let mut half = Proof::default();
        for time in (4..1000).step_by(4) {
            half.add(Some(time - 4), time);
            half.add(Some(time), time);
        }
        assert!(half.is_right() && !half.is_wrong());
    }
}

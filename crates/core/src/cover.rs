//! Which cover belongs to what is playing. Players announce a new song before its
//! cover is there, and some say nothing when it arrives. So the first look often
//! still finds the old one, and it takes a few more.

/// How long after a change to look again, in milliseconds.
const AGAIN: [u64; 4] = [400, 1_500, 4_000, 10_000];

#[derive(Default)]
pub struct Cover {
    /// The title and artist it was read for.
    of: Option<(String, String)>,
    /// The picture on show, by its number.
    shown: Option<u64>,
    /// When to look again, the next one last.
    again: Vec<u64>,
}

impl Cover {
    /// Whether to read the cover now. `news` means the player said that something
    /// about the song has changed.
    pub fn is_due(&mut self, title: &str, artist: &str, news: bool, now: u64) -> bool {
        let same = self.of.as_ref().is_some_and(|(t, a)| t == title && a == artist);
        if !same || news {
            self.again = AGAIN.iter().rev().map(|ms| now + ms).collect();
        }
        if !same {
            self.of = Some((title.into(), artist.into()));
            return true;
        }
        let waiting = self.again.len();
        self.again.retain(|t| *t > now);
        news || self.again.len() < waiting
    }

    /// Takes the number of the picture that was read, if there was one. Returns
    /// whether it is another one than the one on show.
    pub fn found(&mut self, picture: Option<u64>) -> bool {
        let other = self.shown != picture;
        // A cover that cannot be read right now may still be on its way.
        let early = self.again.len() < AGAIN.len() && !self.again.is_empty();
        if !other || (picture.is_none() && early) {
            return false;
        }
        self.shown = picture;
        true
    }

    /// When to look again without any news.
    pub fn next(&self) -> Option<u64> {
        self.again.last().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_cover_replaces_the_old_one() {
        let mut c = Cover::default();
        assert!(c.is_due("One", "A", true, 0) && c.found(Some(1)));
        assert!(!c.is_due("One", "A", false, 100), "only the position moved");
        // The next song, still with the old cover, and no further news.
        assert!(c.is_due("Two", "A", false, 60_000));
        assert!(!c.found(Some(1)));
        assert_eq!(c.next(), Some(60_400));
        assert!(c.is_due("Two", "A", false, 60_400) && !c.found(None), "not ready");
        assert_eq!(c.next(), Some(61_500));
        assert!(c.is_due("Two", "A", false, 61_500) && c.found(Some(2)));
        assert!(c.is_due("Two", "A", false, 90_000) && !c.found(Some(2)));
        assert_eq!(c.next(), None, "then it rests");
    }

    #[test]
    fn a_song_without_a_cover_loses_the_old_one() {
        let mut c = Cover::default();
        assert!(c.is_due("One", "A", true, 0) && c.found(Some(1)));
        assert!(c.is_due("Two", "B", true, 60_000) && c.found(None));
    }
}

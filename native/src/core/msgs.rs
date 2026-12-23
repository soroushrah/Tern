//! (0.18.1) A conversation's messages, each one shared: a copy of the list copies pointers, never the texts. Drawing a
//! chat and saving the state take such a copy at every change (before, every message of the session was copied, 30 times
//! a second while Claude wrote). Changing a message makes it a new one when a copy still has the old one, so "the same
//! pointer" means "not changed": the store (core/store.rs) writes only messages whose pointer is new.
use super::claude::Msg;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Msgs(Vec<Arc<Msg>>);

impl Msgs {
    pub fn new() -> Msgs { Msgs::default() }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn iter(&self) -> Iter<'_> { Iter(self.0.iter()) }
    pub fn get(&self, i: usize) -> Option<&Msg> { self.0.get(i).map(|m| &**m) }
    pub fn first(&self) -> Option<&Msg> { self.get(0) }
    pub fn last(&self) -> Option<&Msg> { self.0.last().map(|m| &**m) }
    /// The message to change (copied first when a drawing or a save still holds it).
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Msg> { self.0.get_mut(i).map(Arc::make_mut) }
    pub fn last_mut(&mut self) -> Option<&mut Msg> { self.0.last_mut().map(Arc::make_mut) }
    /// Change the messages `wants` picks; the others stay shared (there is no `iter_mut`: it would copy them all).
    pub fn each_mut(&mut self, wants: impl Fn(&Msg) -> bool, mut f: impl FnMut(&mut Msg)) { for m in self.0.iter_mut() { if wants(m) { f(Arc::make_mut(m)); } } }
    pub fn push(&mut self, m: Msg) { self.0.push(Arc::new(m)); }
    pub fn insert(&mut self, i: usize, m: Msg) { self.0.insert(i, Arc::new(m)); }
    pub fn remove(&mut self, i: usize) -> Msg { Arc::unwrap_or_clone(self.0.remove(i)) }
    pub fn truncate(&mut self, n: usize) { self.0.truncate(n); }
    pub fn clear(&mut self) { self.0.clear(); }
    pub fn retain(&mut self, f: impl Fn(&Msg) -> bool) { self.0.retain(|m| f(m)); }
    /// Without its first `n` messages.
    pub fn drop_first(&mut self, n: usize) { self.0.drain(..n.min(self.0.len())); }
    /// The messages from place `n` on (shared, not copied).
    pub fn since(&self, n: usize) -> Msgs { Msgs(self.0[n.min(self.0.len())..].to_vec()) }
    /// The last `n` messages (shared, not copied).
    pub fn tail(&self, n: usize) -> Msgs { self.since(self.0.len().saturating_sub(n)) }
    /// The messages as they are shared: the same pointer is the same, unchanged message.
    pub fn shared(&self) -> &[Arc<Msg>] { &self.0 }
}
#[derive(Clone)]
pub struct Iter<'a>(std::slice::Iter<'a, Arc<Msg>>);
impl<'a> Iterator for Iter<'a> { type Item = &'a Msg; fn next(&mut self) -> Option<&'a Msg> { self.0.next().map(|m| &**m) } fn size_hint(&self) -> (usize, Option<usize>) { self.0.size_hint() } fn nth(&mut self, n: usize) -> Option<&'a Msg> { self.0.nth(n).map(|m| &**m) } }
impl DoubleEndedIterator for Iter<'_> { fn next_back(&mut self) -> Option<Self::Item> { self.0.next_back().map(|m| &**m) } }
impl ExactSizeIterator for Iter<'_> {}
impl<'a> IntoIterator for &'a Msgs { type Item = &'a Msg; type IntoIter = Iter<'a>; fn into_iter(self) -> Iter<'a> { self.iter() } }
impl std::ops::Index<usize> for Msgs { type Output = Msg; fn index(&self, i: usize) -> &Msg { &self.0[i] } }
impl std::ops::IndexMut<usize> for Msgs { fn index_mut(&mut self, i: usize) -> &mut Msg { Arc::make_mut(&mut self.0[i]) } }
impl From<Vec<Msg>> for Msgs { fn from(v: Vec<Msg>) -> Msgs { v.into_iter().collect() } }
impl From<Vec<Arc<Msg>>> for Msgs { fn from(v: Vec<Arc<Msg>>) -> Msgs { Msgs(v) } }
impl FromIterator<Msg> for Msgs { fn from_iter<T: IntoIterator<Item = Msg>>(it: T) -> Msgs { Msgs(it.into_iter().map(Arc::new).collect()) } }
impl Extend<Msg> for Msgs { fn extend<T: IntoIterator<Item = Msg>>(&mut self, it: T) { self.0.extend(it.into_iter().map(Arc::new)); } }
impl Serialize for Msgs { fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.collect_seq(self.iter()) } }
impl<'de> Deserialize<'de> for Msgs { fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Msgs, D::Error> { Vec::<Msg>::deserialize(d).map(Msgs::from) } }

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> Msg { Msg::Text { text: s.into(), streaming: false, open: false } }
    /// A change makes a new message only for the one changed, and a copy taken before keeps what it had.
    #[test]
    fn a_copy_shares_what_did_not_change() {
        let mut a: Msgs = vec![t("one"), t("two"), t("three")].into();
        let b = a.clone();
        a[1] = t("2");
        a.each_mut(|m| matches!(m, Msg::Text { text, .. } if text == "three"), |m| *m = t("3"));
        a.push(t("four"));
        assert!(Arc::ptr_eq(&a.shared()[0], &b.shared()[0]) && !Arc::ptr_eq(&a.shared()[1], &b.shared()[1]) && !Arc::ptr_eq(&a.shared()[2], &b.shared()[2]));
        assert_eq!((b.len(), &b[1], &b[2]), (3, &t("two"), &t("three")));
        assert_eq!(serde_json::from_str::<Msgs>(&serde_json::to_string(&a).unwrap()).unwrap(), a, "saved as a plain list, as before");
        assert_eq!(a.tail(2), Msgs::from(vec![t("3"), t("four")]));
    }
}

//! C++ and CUDA calls, by C++ name lookup.
//!
//! - Qualified: `ns::f()`, `A::B::f()` and `::ns::f()` name a function whose
//!   enclosing namespaces and classes end with the written path (or, after a
//!   leading `::`, are exactly it). A namespace reopened in several files is
//!   one scope, so the match compares names, never the namespace
//!   declarations themselves.
//! - Bare, in the caller's own file: what the enclosing function declares, a
//!   member of the enclosing class or of its bases (the receiver is
//!   implicit, also in a definition written out of line), then the enclosing
//!   namespaces out to the file. A name of another namespace may still come
//!   in through a using directive or the argument's type, which no fact
//!   records, and one past a base the graph cannot read may be that base's:
//!   both are candidates, never certain. Another class's member is neither.
use super::linker::{Linked, Linker, Site};
use super::*;

/// What a class and its bases say of a bare name in one of its functions.
enum Member {
    Found(Linked),
    /// A base no declaration stands for could declare it.
    Open,
    /// Neither the class nor any base declares it.
    Absent,
}

impl Linker<'_> {
    /// `declared`: the caller's file's declarations of the bare name.
    pub(super) fn c_enclosing(&self, site: &Site, declared: Vec<u32>) -> Option<Linked> {
        // An explicit constructor and its class spell the same lookup. The
        // class is a fallback only when no accepted constructor stands for it.
        // Keep overloaded constructors as distinct candidates.
        let mut declared = declared;
        if declared.len() > 1 {
            let constructed = declared
                .iter()
                .copied()
                .filter(|id| self.names_its_class(*id))
                .map(|id| self.nodes[id as usize].parent)
                .collect::<HashSet<_>>();
            declared.retain(|id| !constructed.contains(id));
        }
        let strong = |found: Vec<u32>, open: bool| {
            let strong = if open {
                Confidence::Medium
            } else {
                Confidence::High
            };
            let confidence = confidence_for(&found, strong);
            Some((found, "local", confidence))
        };
        let mut open = false;
        let mut path = None;
        for scope in self.chain(Some(site.caller)) {
            let kind = self.kind_of(scope);
            path = self.c_container(scope, kind == "namespace");
            if kind == "namespace" && path.is_some() {
                break;
            }
            let found = declared
                .iter()
                .copied()
                .filter(|id| {
                    let named = if self.names_its_class(*id) {
                        self.nodes[*id as usize].parent
                    } else {
                        *id
                    };
                    self.nodes[named as usize].parent == scope
                })
                .collect::<Vec<_>>();
            if !found.is_empty() {
                return strong(found, open);
            }
            let classes = if TYPE_DECLARATION_KINDS.contains(&kind) {
                vec![scope]
            } else if self.owners.contains_key(&scope) {
                self.c_owner_classes(site, scope)
            } else {
                continue;
            };
            match self.c_member(site, &classes) {
                Member::Found(linked) => return Some(linked),
                Member::Open => open = true,
                Member::Absent => {}
            }
        }
        let mut path = path.unwrap_or_default();
        loop {
            let found = declared
                .iter()
                .copied()
                .filter(|id| self.c_container(*id, false).as_ref() == Some(&path))
                .collect::<Vec<_>>();
            if !found.is_empty() {
                return strong(found, open);
            }
            if path.pop().is_none() {
                break;
            }
        }
        let unsettled = self
            .chain(Some(site.caller))
            .chain([self.file_of(site.caller)])
            .any(|id| self.unsettled.contains(&id));
        let candidates = declared
            .into_iter()
            .filter(|id| {
                let parent = self.nodes[*id as usize].parent;
                unsettled
                    || match parent {
                        NONE => true,
                        // A prototype in a function's body names the file's
                        // function; a type there is that body's.
                        _ if matches!(self.kind_of(parent), "function" | "method") => {
                            self.kind_of(*id) == "function"
                        }
                        _ => {
                            open || self.kind_of(parent) == "namespace" || self.names_its_class(*id)
                        }
                    }
            })
            .collect::<Vec<_>>();
        (!candidates.is_empty()).then_some((candidates, "local", Confidence::Medium))
    }

    /// Whether `id` is a constructor written in its class: it carries the
    /// class's name, so it is named wherever the class is.
    fn names_its_class(&self, id: u32) -> bool {
        let node = &self.nodes[id as usize];
        node.parent != NONE
            && TYPE_DECLARATION_KINDS.contains(&self.kind_of(node.parent))
            && self.nodes[node.parent as usize].name == node.name
    }

    /// The bare name as a member of `classes` (the declarations of one class)
    /// or of their bases; `classes` is empty for a class no declaration
    /// stands for.
    fn c_member(&self, site: &Site, classes: &[u32]) -> Member {
        let mut targets = BTreeSet::new();
        let mut weakest = Confidence::High;
        let mut via = "receiver-type";
        for class in classes {
            if let Some((members, found_via, confidence)) =
                self.bound_member(site, *class, false, Confidence::High, "receiver-type")
            {
                targets.extend(members);
                weakest = weakest.max(confidence);
                via = found_via;
            }
        }
        if !targets.is_empty() {
            let targets = targets.into_iter().collect::<Vec<_>>();
            let confidence = confidence_for(&targets, weakest);
            return Member::Found((targets, via, confidence));
        }
        if classes.is_empty() || self.open_bases(classes) {
            Member::Open
        } else {
            Member::Absent
        }
    }

    /// Whether `classes` or a base of theirs extends a type no declaration
    /// stands for.
    fn open_bases(&self, classes: &[u32]) -> bool {
        let mut pending = classes.to_vec();
        let mut seen = HashSet::default();
        while let Some(class) = pending.pop() {
            if !seen.insert(class) {
                continue;
            }
            if self.bases.unresolved.contains(&class) {
                return true;
            }
            let bases = self.bases.parents.get(&class).into_iter().flatten();
            pending.extend(bases.map(|(base, _)| *base));
        }
        false
    }

    /// The class a function defined out of line (`int Widget::paint() {}`)
    /// belongs to: the declarations its written scope names, those the
    /// caller's file sees before any other.
    fn c_owner_classes(&self, site: &Site, function: u32) -> Vec<u32> {
        let Some(path) = self.c_container(function, false) else {
            return Vec::new();
        };
        let Some(name) = path.last() else {
            return Vec::new();
        };
        let classes = self
            .named(site.caller, name)
            .filter(|id| (self.is_type)(*id) && self.c_container(*id, true).as_ref() == Some(&path))
            .collect::<Vec<_>>();
        let near = classes
            .iter()
            .copied()
            .filter(|id| self.near(site, *id))
            .collect::<Vec<_>>();
        if near.is_empty() { classes } else { near }
    }

    /// The namespaces and classes that hold `id`, outermost first, a
    /// definition's written scope included (with `itself`, `id` too): `None`
    /// for a declaration in a function's body. An anonymous namespace is its
    /// enclosing scope, a macro belongs to the file, and a constructor is
    /// named where its class is.
    fn c_container(&self, id: u32, itself: bool) -> Option<Vec<&str>> {
        if self.kind_of(id) == "macro" {
            return Some(Vec::new());
        }
        let mut path = Vec::new();
        if itself {
            path.extend(c_segments(self.name_of(id)));
        }
        if let Some(owner) = self.owners.get(&id) {
            path.extend(c_segments(owner));
        }
        for scope in self.chain(Some(self.nodes[id as usize].parent)) {
            if matches!(self.kind_of(scope), "function" | "method") {
                return None;
            }
            path.extend(c_segments(self.name_of(scope)));
        }
        if !itself && self.names_its_class(id) {
            path.remove(0);
        }
        path.reverse();
        Some(path)
    }

    /// A C-family call through a `::` path: a qualifier that is no value
    /// (see [`Site::value_qualifier`]) and no `this`.
    pub(super) fn c_family_path(&self, site: &Site) -> bool {
        !site.qualifier.is_empty()
            && !site.value_qualifier
            && !site.receiver()
            && self.scope.families.get(self.file_of(site.caller) as usize) == Some(&"system")
    }

    /// The declarations a [`Self::c_family_path`] call names; `None` when
    /// none, or several scopes the caller's scope cannot choose, match.
    pub(super) fn c_family_qualified(&self, site: &Site) -> Option<Linked> {
        let absolute = site.qualifier.starts_with("::");
        let written = site
            .qualifier
            .split("::")
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        let matching = self
            .named(site.caller, site.name)
            .filter(|id| (site.accept)(*id) || (self.recovered)(*id))
            .filter_map(|id| {
                let scope = self.scope_of(id)?;
                let fits = if absolute {
                    scope == written
                } else {
                    scope.ends_with(&written)
                };
                fits.then_some((scope, id))
            })
            .collect::<Vec<_>>();
        // A C++ caller sees what its translation unit declares: its own
        // file, its directory, the headers it includes. A match only in an
        // unrelated file (a vendored copy, another program) is a name match.
        let caller_file = self.file_of(site.caller);
        let near = matching
            .iter()
            .filter(|(_, id)| self.file_of(*id) == caller_file || self.near(site, *id))
            .cloned()
            .collect::<Vec<_>>();
        let far = near.is_empty();
        let matching = if far { matching } else { near };
        let (first, _) = matching.first()?;
        let pool = matching.iter().map(|(_, id)| *id).collect::<Vec<_>>();
        let (pool, via, strong) = if matching.iter().all(|(scope, _)| scope == first) {
            // Overloads of one scope all stay candidates; a scope the call
            // spells completely is its exact name.
            let strong = if first.len() == written.len() {
                Confidence::High
            } else {
                Confidence::Medium
            };
            (pool, "qualified", strong)
        } else {
            let (id, via) = self.pick(site, &pool)?;
            (vec![id], via, Confidence::Medium)
        };
        // A recovered declaration in the choice may be the one meant.
        let targets = site.accepted(pool.iter().copied());
        if targets.is_empty() || targets.len() < pool.len() {
            return None;
        }
        let confidence = if far {
            Confidence::Low
        } else {
            confidence_for(&targets, strong)
        };
        Some((targets, via, confidence))
    }

    /// Names of the namespaces and classes enclosing `id`, outermost first.
    fn scope_of(&self, id: u32) -> Option<Vec<&str>> {
        let mut scope = Vec::new();
        let mut parent = self.nodes.get(id as usize)?.parent;
        while parent != NONE {
            let node = self.nodes.get(parent as usize)?;
            scope.push(self.strings.get(node.name as usize)?.as_str());
            parent = node.parent;
            if scope.len() > 64 {
                return None;
            }
        }
        scope.reverse();
        Some(scope)
    }
}

/// The scopes a declaration's name spells, innermost first: `b` and `a` of
/// `namespace a::b`, none for an anonymous namespace.
fn c_segments(name: &str) -> impl Iterator<Item = &str> {
    name.rsplit("::")
        .filter(|segment| !segment.is_empty() && !segment.starts_with('('))
}

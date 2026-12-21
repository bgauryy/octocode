//! Overload signatures with no body (`@overload def f(a): ...`, a TypeScript
//! `function f(a: number): void;`) declare no function of their own: the one
//! implementation beside them is what a call reaches.
use super::*;

impl<'a> Projector<'a> {
    /// Fills [`Symbols::definitions`] with each signature-only declaration
    /// (outside the C family, which `c_definitions` pairs by linkage) and
    /// the one same-name, same-scope declaration of its file that has a body.
    pub(super) fn overload_stubs(&self, symbols: &mut Symbols<'a>) {
        for (file, facts) in &self.built.facts {
            if link_family(self.lang(file)) == "system" {
                continue;
            }
            let Some(index) = symbols.indexes.get(file.as_str()) else {
                continue;
            };
            let mut scopes = HashMap::<(u32, &str), (Vec<u32>, Vec<u32>)>::default();
            for decl in &facts.declarations {
                let Some(&id) = index.decl_nodes.get(decl.id.as_str()) else {
                    continue;
                };
                let callable = symbols
                    .targets
                    .get(id as usize)
                    .is_some_and(|bits| bits & CALL_TARGET != 0);
                if !callable {
                    continue;
                }
                let (stubs, bodies) = scopes
                    .entry((self.nodes[id as usize].parent, decl.name.as_str()))
                    .or_default();
                if decl.prototype { stubs } else { bodies }.push(id);
            }
            for (stubs, bodies) in scopes.into_values() {
                if let [implementation] = bodies[..] {
                    for stub in stubs {
                        symbols.definitions.insert(stub, implementation);
                    }
                }
            }
        }
    }
}

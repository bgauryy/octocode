//! Recover the item type for a single Some(item) binding. The binding's
//! lexical start must match the pattern: a later shadow always wins.
use super::*;

impl<'t> ReceiverTypes<'t> {
    pub(super) fn rust_pattern_receiver(
        &mut self,
        from: usize,
        path: &[Node<'t>],
        name: &str,
        content: &str,
    ) -> Option<String> {
        let value = path.iter().rev().find_map(|&node| {
            let (pattern, value) = match kind_of(node) {
                "match_arm" => {
                    let p = node.child_by_field_name("pattern")?;
                    (p.end_byte() == from).then_some(())?;
                    (
                        p.named_child(0)?,
                        ancestor(self.root, node, &["match_expression"])?
                            .child_by_field_name("value")?,
                    )
                }
                "if_expression" | "while_expression" => {
                    let body = node
                        .child_by_field_name("consequence")
                        .or_else(|| node.child_by_field_name("body"))?;
                    path.iter().any(|n| n.id() == body.id()).then_some(())?;
                    let cond = node.child_by_field_name("condition")?;
                    (kind_of(cond) == "let_condition" && cond.end_byte() == from).then_some(())?;
                    (
                        cond.child_by_field_name("pattern")?,
                        cond.child_by_field_name("value")?,
                    )
                }
                _ => return None,
            };
            (kind_of(pattern) == "tuple_struct_pattern"
                && pattern.named_child_count() == 2
                && node_text(pattern.child_by_field_name("type")?, content)? == "Some"
                && node_text(pattern.named_child(1)?, content)? == name)
                .then_some(value)
        })?;
        let (sequence, method) = self
            .lang
            .member_parts(value.child_by_field_name("function")?)?;
        let method = node_text(method, content)?;
        let args = value.child_by_field_name("arguments")?.named_child_count();
        // Indexing can also yield a slice. Limit this inference to zero-argument selectors.
        (args == 0
            && matches!(
                method,
                "first"
                    | "last"
                    | "first_mut"
                    | "last_mut"
                    | "front"
                    | "back"
                    | "pop"
                    | "pop_front"
                    | "pop_back"
            ))
        .then_some(())?;
        let ty = if kind_of(sequence) == "identifier" {
            self.rust_local_declaration(sequence, path, content)?
                .child_by_field_name("type")?
        } else {
            let (object, field) = self.lang.member_parts(sequence)?;
            let owner = self.rust_owner(object, path, content)?;
            self.rust_field_type(&owner, node_text(field, content)?, content)?
        };
        let ty = deref_type(ty)?;
        (kind_of(ty) == "generic_type").then_some(())?;
        let container = last_segment(node_text(ty.child_by_field_name("type")?, content)?);
        if !matches!(container, "Vec" | "VecDeque" | "LinkedList") {
            return None;
        }
        let args = ty.child_by_field_name("type_arguments")?;
        (args.named_child_count() == 1).then_some(())?;
        self.rust_type(args.named_child(0)?, content)
    }

    fn rust_local_declaration(
        &mut self,
        object: Node<'t>,
        path: &[Node<'t>],
        content: &str,
    ) -> Option<Node<'t>> {
        let from = self
            .local(object, path, node_text(object, content)?, content)?
            .from;
        let last = self
            .root
            .descendant_for_byte_range(from.checked_sub(1)?, from)?;
        let declaration = ancestor(self.root, last, &["parameter", "let_declaration"])?;
        (declaration.end_byte() == from
            && declaration
                .child_by_field_name("pattern")
                .and_then(|p| node_text(p, content))
                == node_text(object, content))
        .then_some(declaration)
    }

    fn rust_field_type(&mut self, owner: &str, field: &str, content: &str) -> Option<Node<'t>> {
        let declaration = self.unique_type(owner, content)?;
        let body = declaration.child_by_field_name("body")?;
        let mut fields = named_children(body).into_iter().filter(|n| {
            n.child_by_field_name("name")
                .and_then(|n| node_text(n, content))
                == Some(field)
        });
        let first = fields.next()?;
        fields.next().is_none().then_some(())?;
        first.child_by_field_name("type")
    }

    fn rust_owner(&mut self, object: Node<'t>, path: &[Node<'t>], content: &str) -> Option<String> {
        if kind_of(object) == "self" {
            return self.rust_self(object, "Self".to_owned(), content);
        }
        let decl = self.rust_local_declaration(object, path, content)?;
        if let Some(ty) = decl.child_by_field_name("type") {
            let ty = deref_type(ty)?;
            if let Some(args) = ty.child_by_field_name("type_arguments")
                && matches!(
                    last_segment(node_text(ty.child_by_field_name("type")?, content)?),
                    "MutexGuard" | "RwLockReadGuard" | "RwLockWriteGuard"
                )
            {
                return self.rust_type(named_children(args).last().copied()?, content);
            }
            return self.rust_type(ty, content);
        }
        // The default of unwrap_or_else has the same type as the result.
        // For a guard, use the explicitly typed lock field on self.
        let mut init = decl.child_by_field_name("value")?;
        if let Some((_, method)) = init
            .child_by_field_name("function")
            .and_then(|f| self.lang.member_parts(f))
            && node_text(method, content)? == "unwrap_or_else"
        {
            let closure = init.child_by_field_name("arguments")?.named_child(0)?;
            (kind_of(closure) == "closure_expression").then_some(())?;
            init = closure.child_by_field_name("body")?;
        }
        let (lock, method) = self
            .lang
            .member_parts(init.child_by_field_name("function")?)?;
        let (base, field) = self.lang.member_parts(lock)?;
        (kind_of(base) == "self" && node_text(method, content)? == "lock").then_some(())?;
        let owner = self.rust_self(base, "Self".to_owned(), content)?;
        let ty = self.rust_field_type(&owner, node_text(field, content)?, content)?;
        (last_segment(node_text(ty.child_by_field_name("type")?, content)?) == "Mutex")
            .then_some(())?;
        self.rust_type(
            ty.child_by_field_name("type_arguments")?.named_child(0)?,
            content,
        )
    }
}

fn deref_type(mut node: Node<'_>) -> Option<Node<'_>> {
    while kind_of(node) == "reference_type" {
        node = node.child_by_field_name("type")?;
    }
    Some(node)
}

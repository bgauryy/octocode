//! Each requested review has a private reply channel owned by its originating chat.
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use crate::app::App;
use crate::scm::diff::multi_buffer::MultiBufferReview;

#[derive(Default)]
pub(super) struct ChatReviews(HashMap<Option<String>, Review>);

enum Review {
    Loading(String, Receiver<MultiBufferReview>),
    Ready(MultiBufferReview),
}

impl Review {
    fn client(&self) -> &str {
        match self {
            Self::Loading(client, _) => client,
            Self::Ready(review) => &review.client,
        }
    }
}

impl ChatReviews {
    pub(super) fn remove_client(&mut self, client: &str) {
        self.0.retain(|_, review| review.client() != client);
    }
}

impl App {
    fn chat_reviews(&mut self) -> (&Option<String>, &mut ChatReviews) {
        let slot = self.agent.acp.clamp_active_slot();
        if slot == 0 {
            (&self.agent.acp.session_id, &mut self.agent.acp.reviews)
        } else {
            let worktree = &mut self.agent.acp.worktree_slots[slot - 1];
            (&worktree.session_id, &mut worktree.reviews)
        }
    }

    pub(super) fn inline_client(&mut self) -> Option<String> {
        let (session, reviews) = self.chat_reviews();
        reviews
            .0
            .get(session)
            .map(|review| review.client().to_owned())
    }

    pub(crate) fn toggle_inline_review(&mut self, client: &str) {
        let (session, reviews) = self.chat_reviews();
        if reviews
            .0
            .get(session)
            .is_some_and(|review| review.client() == client)
        {
            reviews.0.remove(session);
            return;
        }
        let Some(changes) = self.agent.changesets.peek_client(client) else {
            return;
        };
        let tx = self.begin_inline_review(client);
        let client = client.to_owned();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let entries = changes
                .files
                .into_iter()
                .map(super::revert::review_entry)
                .collect();
            if tx.send(MultiBufferReview::new(client, entries)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn begin_inline_review(&mut self, client: &str) -> Sender<MultiBufferReview> {
        let (tx, rx) = channel();
        let (session, reviews) = self.chat_reviews();
        reviews
            .0
            .insert(session.clone(), Review::Loading(client.to_owned(), rx));
        tx
    }

    pub(super) fn active_inline_review(&mut self) -> Option<&mut MultiBufferReview> {
        let (session, reviews) = self.chat_reviews();
        let status = reviews.0.get_mut(session)?;
        if let Review::Loading(_, rx) = status {
            match rx.try_recv() {
                Ok(review) => *status = Review::Ready(review),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    reviews.0.remove(session);
                    return None;
                }
            }
        }
        match reviews.0.get_mut(session)? {
            Review::Ready(review) => Some(review),
            Review::Loading(..) => None,
        }
    }
}

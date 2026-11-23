use super::{ExternalId, ProviderFailure, TicketWebhookFormat, UntrustedText};
use crate::ProtocolSecret;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketEventKind {
    ItemCreated,
    ItemUpdated,
    ItemArchived,
    ItemDeleted,
    CommentCreated,
    CommentUpdated,
    CommentDeleted,
}

impl TicketEventKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ItemCreated => "item_created",
            Self::ItemUpdated => "item_updated",
            Self::ItemArchived => "item_archived",
            Self::ItemDeleted => "item_deleted",
            Self::CommentCreated => "comment_created",
            Self::CommentUpdated => "comment_updated",
            Self::CommentDeleted => "comment_deleted",
        }
    }

    #[must_use]
    pub const fn checks_eligibility(self) -> bool {
        matches!(self, Self::ItemCreated | Self::ItemUpdated)
    }

    #[must_use]
    pub const fn is_comment(self) -> bool {
        matches!(
            self,
            Self::CommentCreated | Self::CommentUpdated | Self::CommentDeleted
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketCommentDelivery {
    pub id: ExternalId,
    pub actor_id: Option<ExternalId>,
    pub body: Option<UntrustedText>,
}

/// An authenticated event is an observation, independent of current provider
/// state. An absent project or work-item identity stays unknown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketWebhookDelivery {
    pub delivery_id: ExternalId,
    pub event_id: Option<ExternalId>,
    pub format: TicketWebhookFormat,
    pub kind: TicketEventKind,
    pub project_id: Option<ExternalId>,
    pub work_item_id: Option<ExternalId>,
    pub comment: Option<TicketCommentDelivery>,
    pub body_sha256: [u8; 32],
}

pub trait TicketWebhookVerifier: Send + Sync {
    /// # Errors
    /// Rejects invalid authentication, routing or protocol without reflecting input.
    fn verify_webhook_delivery(
        &self,
        secret: &ProtocolSecret,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
        expected_project: &ExternalId,
    ) -> Result<TicketWebhookDelivery, ProviderFailure>;
}

//! Signatures, and putting one into the body of a message.

use super::{AccountId, Block, BlockRole, RichDoc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignatureId(i64);

impl SignatureId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub id: SignatureId,
    pub account: AccountId,
    pub name: String,
    pub body: RichDoc,
    pub default_new: bool,
    pub default_reply: bool,
}

impl Signature {
    pub fn is_default(&self, kind: MessageKind) -> bool {
        match kind {
            MessageKind::New => self.default_new,
            MessageKind::Reply => self.default_reply,
        }
    }
}

/// What a default signature is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    New,
    /// Replies and forwards.
    Reply,
}

impl RichDoc {
    /// The blocks of the signature that is in this message.
    pub fn signature_blocks(&self) -> impl Iterator<Item = &Block> {
        self.blocks
            .iter()
            .filter(|block| block.role == BlockRole::Signature)
    }

    /// Puts `signature` where the current one is, or else above the quote, or at the end. `None`
    /// takes the current one out. There is always a block before it to write the message in.
    pub fn set_signature(&mut self, signature: Option<&RichDoc>) {
        let start_of = |role| self.blocks.iter().position(|block| block.role == role);
        let at = start_of(BlockRole::Signature).or(start_of(BlockRole::Quoted));
        self.blocks
            .retain(|block| block.role != BlockRole::Signature);
        let mut at = at.unwrap_or(self.blocks.len());
        if at == 0 {
            self.blocks.insert(0, Block::empty());
            at = 1;
        }
        let blocks = signature.into_iter().flat_map(|doc| &doc.blocks);
        let blocks = blocks.cloned().map(|block| Block {
            role: BlockRole::Signature,
            ..block
        });
        self.blocks.splice(at..at, blocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> RichDoc {
        RichDoc::from_plain_text(text)
    }

    fn signature_text(doc: &RichDoc) -> Vec<String> {
        doc.signature_blocks().map(Block::text).collect()
    }

    #[test]
    fn a_new_message_starts_with_a_line_to_write_in() {
        let mut doc = RichDoc::default();
        doc.set_signature(Some(&text("Sam\nExample Ltd")));
        assert_eq!(doc.plain_text(), "\nSam\nExample Ltd");
        assert_eq!(doc.blocks[0].role, BlockRole::Written);
        assert_eq!(signature_text(&doc), ["Sam", "Example Ltd"]);
    }

    #[test]
    fn a_signature_is_replaced_where_it_is() {
        let mut doc = text("Hi");
        doc.set_signature(Some(&text("Sam\nExample Ltd")));
        doc.blocks.push(Block::paragraph("Quoted"));
        doc.set_signature(Some(&text("S.")));
        assert_eq!(doc.plain_text(), "Hi\nS.\nQuoted");
        doc.set_signature(None);
        assert_eq!(doc, text("Hi\nQuoted"));
    }

    #[test]
    fn a_signature_added_later_goes_above_the_quote() {
        let mut doc = text("Hi");
        let quoted = Block {
            role: BlockRole::Quoted,
            ..Block::paragraph("Quoted")
        };
        doc.blocks.push(quoted);
        doc.set_signature(Some(&text("Sam")));
        assert_eq!(doc.plain_text(), "Hi\nSam\nQuoted");
    }
}

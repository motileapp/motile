//! What an agent is told of the side chats a message points it at.

use motile_protocol::wire::SideChatMention;

/// The message as the agent reads it, with a line for each side chat it points at.
pub fn told(mut told: String, side_chats: &[SideChatMention]) -> String {
    for side_chat in side_chats {
        if !told.is_empty() {
            told.push('\n');
        }
        told.push_str(&format!(
            "The user points you at their side chat \"{}\". Read it with read_thread \
             {{\"thread_id\":\"{}\",\"view\":\"activity\"}} as far as you need.",
            side_chat.title, side_chat.thread_id
        ));
    }
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_chat_is_told_after_the_message() {
        let side_chats = [SideChatMention { thread_id: "s1".into(), title: "Why clamp".into() }];
        let told = told("Go on".into(), &side_chats);
        assert!(told.starts_with("Go on\nThe user points you at their side chat \"Why clamp\"."));
        assert!(told.contains(r#"{"thread_id":"s1","view":"activity"}"#));
        assert_eq!(super::told("Go on".into(), &[]), "Go on");
    }
}

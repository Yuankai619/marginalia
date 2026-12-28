//! GPUI switches nested ordered markers to letters. Render each nested ordered
//! list as a fresh Markdown root so it uses decimal ordinals and honors its start.

use gpui_kit::{
    App, IntoElement, WeakEntity, Window,
    base::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node},
    div,
};

use super::Markdown;

pub(super) struct Numbering(pub WeakEntity<Markdown>);

fn nested(node: &Node, source: &str) -> Option<String> {
    let Node::List(list) = node else { return None };
    let span = node.position()?;
    if !list.ordered || span.start.column <= 1 {
        return None;
    }
    let prefix = source.get(..span.start.offset)?.rsplit('\n').next()?;
    if !prefix.chars().all(|ch| ch.is_whitespace() || ch == '>') {
        return None;
    }
    let body = source.get(span.start.offset..span.end.offset)?;
    let mut lines = body.split('\n');
    let mut out = lines.next()?.to_string();
    for line in lines {
        out.push('\n');
        out.push_str(line.strip_prefix(prefix).unwrap_or(line));
    }
    Some(out)
}

impl MarkdownPlugin for Numbering {
    fn name(&self) -> &str {
        "decimal-list"
    }
    fn is_block(&self) -> bool {
        true
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        Some(MarkdownNode::new("decimal-list", ()).text(nested(node, cx.source())?))
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(view) = self.0.upgrade() else { return div().into_any_element() };
        let start = node.source_range().map_or(0, |span| span.start);
        view.read(cx).text(format!("numbered-{start}").into(), node.as_text().to_owned().into(), self.0.clone(), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_starts_and_continuations_survive_each_level() {
        let source = "1. 第一層\n   1. **第二層**\n      1. 第三層\n   2. [講解](video:demo?t=2)";
        let ast = markdown::to_mdast(source, &markdown::ParseOptions::gfm()).unwrap();
        let list = &ast.children().unwrap()[0];
        assert!(nested(list, source).is_none());
        let inner = &list.children().unwrap()[0].children().unwrap()[1];
        let text = nested(inner, source).unwrap();
        assert_eq!(text, "1. **第二層**\n   1. 第三層\n2. [講解](video:demo?t=2)");
        let ast = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()).unwrap();
        assert!(nested(&ast.children().unwrap()[0], &text).is_none());
    }
}

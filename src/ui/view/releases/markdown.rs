use super::*;
use gpui::{FontStyle, HighlightStyle, InteractiveText, StyledText};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Default)]
struct Block {
    text: String,
    runs: Vec<(Range<usize>, HighlightStyle)>,
    links: Vec<(Range<usize>, String)>,
    indent: usize,
    heading: bool,
    code: bool,
    quote: bool,
    rule: bool,
}

impl Block {
    fn push(&mut self, value: &str, style: HighlightStyle) {
        let start = self.text.len();
        self.text.push_str(value);
        if start < self.text.len() && style != HighlightStyle::default() {
            self.runs.push((start..self.text.len(), style));
        }
    }

    fn view(self, index: usize) -> Div {
        if self.rule {
            return div().h(px(1.)).bg(rgb(theme().button)).flex_shrink_0();
        }
        let block = div()
            .flex_shrink_0()
            .ml(px(self.indent.min(8) as f32 * GUTTER))
            .when(self.heading, |d| {
                d.text_lg().font_weight(FontWeight::SEMIBOLD).mt_1()
            })
            .when(self.quote, |d| {
                d.border_l_2()
                    .border_color(rgb(accent()))
                    .pl_3()
                    .text_color(rgb(theme().muted))
            })
            .when(self.code, |d| {
                d.bg(rgb(theme().bg))
                    .rounded_md()
                    .p_2()
                    .font_family(if cfg!(windows) {
                        "Consolas"
                    } else {
                        "monospace"
                    })
            });
        let text = StyledText::new(self.text).with_highlights(self.runs);
        if self.links.is_empty() {
            return block.child(text);
        }
        let (ranges, urls): (Vec<_>, Vec<_>) = self.links.into_iter().unzip();
        block.child(
            InteractiveText::new(("release-link", index), text)
                .on_click(ranges, move |i, _, cx| cx.open_url(&urls[i])),
        )
    }
}

fn parse(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut block = Block::default();
    let mut lists = Vec::new();
    let mut quotes = 0usize;
    let mut styles = Vec::new();
    let mut style = HighlightStyle::default();
    let mut link = None;
    let flush = |block: &mut Block, blocks: &mut Vec<Block>| {
        if !block.text.trim().is_empty() || block.rule {
            blocks.push(std::mem::take(block));
        } else {
            *block = Block::default();
        }
    };
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { .. } | Tag::TableHead => block.heading = true,
                Tag::BlockQuote(_) => {
                    flush(&mut block, &mut blocks);
                    quotes += 1;
                }
                Tag::List(start) => {
                    flush(&mut block, &mut blocks);
                    lists.push(start);
                }
                Tag::Item => {
                    block.indent = lists.len().saturating_sub(1);
                    if let Some(Some(n)) = lists.last_mut() {
                        block.text.push_str(&format!("{n}.  "));
                        *n += 1;
                    } else {
                        block.text.push_str("•  ");
                    }
                }
                Tag::TableCell if !block.text.is_empty() => block.text.push_str("    │    "),
                Tag::CodeBlock(_) => block.code = true,
                Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. } => {
                    styles.push(style);
                    match tag {
                        Tag::Strong => style.font_weight = Some(FontWeight::BOLD),
                        Tag::Emphasis => style.font_style = Some(FontStyle::Italic),
                        Tag::Strikethrough => style.strikethrough = Some(Default::default()),
                        Tag::Link { dest_url, .. }
                            if dest_url.starts_with("https://")
                                && !dest_url.contains(char::is_control) =>
                        {
                            link = Some((block.text.len(), dest_url.into_string()));
                            style.color = Some(rgb(accent()).into());
                            style.underline = Some(Default::default());
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::TableHead
                | TagEnd::TableRow => {
                    block.quote = quotes > 0;
                    flush(&mut block, &mut blocks);
                }
                TagEnd::BlockQuote(_) => quotes -= 1,
                TagEnd::List(_) => {
                    lists.pop();
                }
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link => {
                    if tag == TagEnd::Link
                        && let Some((start, url)) = link.take()
                    {
                        block.links.push((start..block.text.len(), url));
                    }
                    style = styles.pop().unwrap();
                }
                _ => {}
            },
            Event::Text(text) => block.push(&text, style),
            Event::Code(code) => block.push(
                &code,
                HighlightStyle {
                    background_color: Some(rgb(theme().button).into()),
                    ..style
                },
            ),
            Event::HardBreak => block.text.push('\n'),
            Event::SoftBreak => block.text.push(' '),
            Event::TaskListMarker(done) => {
                block.text.push_str(if done { "[✓] " } else { "[ ] " })
            }
            Event::Rule => {
                block.rule = true;
                flush(&mut block, &mut blocks);
            }
            // Never execute embedded HTML or fetch images. Image alt text comes as Text.
            _ => {}
        }
    }
    flush(&mut block, &mut blocks);
    blocks
}

pub(super) fn render(body: &str) -> Div {
    let blocks = parse(body);
    if blocks.is_empty() {
        return note(t!(
            "У этой версии нет описания.",
            "This release has no notes."
        ));
    }
    div().child(motion::Scroll {
        viewport: column()
            .id("release-notes")
            .max_h(px(345.))
            .bg(rgb(theme().side))
            .rounded_md(),
        body: column()
            .p(px(GUTTER))
            .gap_2()
            .text_sm()
            .children(blocks.into_iter().enumerate().map(|(i, b)| b.view(i))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_styles_and_links_use_utf8_offsets() {
        let blocks = parse(
            "## Изменения\n\n- **Новая *мышь*** и [драйвер](https://github.com/)\n  - `DPI`\n\n> Примечание",
        );
        assert!(blocks[0].heading);
        let b = &blocks[1];
        assert_eq!(&b.text[b.links[0].0.clone()], "драйвер");
        let (range, style) = &b.runs[1];
        assert_eq!(&b.text[range.clone()], "мышь");
        assert_eq!(style.font_weight, Some(FontWeight::BOLD));
        assert_eq!(style.font_style, Some(FontStyle::Italic));
        assert_eq!(blocks[2].indent, 1);
        assert!(blocks[2].runs[0].1.background_color.is_some());
        assert!(blocks[3].quote);
    }
    #[test]
    fn ignores_html_and_non_https_actions() {
        assert!(parse("<!-- hidden -->").is_empty());
        let b = parse(
            "[local](file:///tmp/x) [run](javascript:alert) ![alt](https://example.com/image)",
        );
        assert_eq!(b[0].text, "local run alt");
        assert!(b[0].links.is_empty());
    }
}

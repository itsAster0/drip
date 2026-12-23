//! The screen that the library shows until it runs scripts: a field, and 10,000 rows that count how often they were tapped.
//! It uses the engine as a script's views will.

use drip_engine::layout::*;

const ROWS: usize = 10_000;

// Places in the table of colours.
const PAGE: Color = Color::Named(0);
const CARD: Color = Color::Named(1);
const INK: Color = Color::Named(2);
const SOFT: Color = Color::Named(3);
const ACCENT: Color = Color::Named(4);

const LIGHT: [u32; 5] = [
    0xfff4_f5f8,
    0xffff_ffff,
    0xff16_181d,
    0xff5d_6472,
    0xff2b_6cff,
];
const DARK: [u32; 5] = [
    0xff0f_1115,
    0xff1a_1d24,
    0xfff2_f3f5,
    0xffa3_aab8,
    0xff7b_a5ff,
];

pub struct Demo {
    tree: Tree,
    window: Option<Window>,
    parts: Option<Parts>,
    /// How often each row was tapped.
    taps: Vec<u32>,
    name: String,
    /// The user wants to leave.
    pub done: bool,
}

struct Parts {
    page: Id,
    hello: Id,
    list: List,
}

/// How large a unit and a letter are. Everything else follows from the two.
#[derive(Clone, Copy)]
struct Scale {
    unit: f32,
    letters: f32,
}

impl Scale {
    fn style(self, size: f32, color: Color) -> Style {
        Style {
            size: size * self.letters,
            color,
            ..Style::default()
        }
    }

    fn text(self, text: String, size: f32, color: Color) -> Content {
        let style = self.style(size, color);
        Content::Text(Paragraph {
            style: style.clone(),
            pieces: vec![Piece { text, style }],
            ..Paragraph::default()
        })
    }

    fn card(self, tapped: bool) -> Look {
        Look {
            fill: CARD,
            corners: [12.0 * self.unit; 4],
            border: if tapped { 2.0 * self.unit } else { 0.0 },
            border_color: ACCENT,
            pressed: Some(Pressed {
                opacity: 0.6,
                scale: 1.0,
                fill: CARD,
            }),
            ..Look::default()
        }
    }

    fn count(self, taps: u32) -> Content {
        let text = match taps {
            0 => "not yet".into(),
            1 => "1 tap".into(),
            _ => format!("{taps} taps"),
        };
        self.text(text, 14.0, if taps > 0 { ACCENT } else { SOFT })
    }

    fn row(self, tree: &mut Tree, row: usize, card: Id, taps: u32) -> Result<(), Refused> {
        let values = Values {
            pad: [[16.0; 2], [14.0; 2]],
            size: [Size::Fill(1.0), Size::Fit],
            ..Values::default()
        };
        tree.set_values(card, values)?;
        tree.set_look(card, Some(self.card(taps > 0)))?;
        tree.set_hears(card, hears::TAP)?;
        tree.set_says(
            card,
            Some(Says {
                role: Role::Button,
                ..Says::default()
            }),
        )?;
        let line = add(
            tree,
            card,
            Kind::Row,
            Values {
                gap: 12.0,
                justify: Justify::Between,
                ..Values::default()
            },
        )?;
        let mut title = format!("Row {}", row + 1);
        if row % 7 == 3 {
            title += " has a longer name, so it needs more than one line on a phone";
        }
        add_leaf(tree, line, self.text(title, 16.0, INK), Values::default())?;
        add_leaf(tree, line, self.count(taps), Values::default())?;
        Ok(())
    }
}

fn add(tree: &mut Tree, parent: Id, kind: Kind, values: Values) -> Result<Id, Refused> {
    let id = tree.add(kind);
    tree.set_values(id, values)?;
    tree.insert(parent, usize::MAX, id)?;
    Ok(id)
}

fn add_leaf(tree: &mut Tree, parent: Id, content: Content, values: Values) -> Result<Id, Refused> {
    let id = tree.add_leaf(content);
    tree.set_values(id, values)?;
    tree.insert(parent, usize::MAX, id)?;
    Ok(id)
}

fn hello(name: &str) -> String {
    if name.is_empty() {
        "Tap a row, or type your name".into()
    } else {
        format!("Hello, {name}")
    }
}

impl Demo {
    pub fn new() -> Self {
        Demo {
            tree: Tree::new(),
            window: None,
            parts: None,
            taps: vec![0; ROWS],
            name: String::new(),
            done: false,
        }
    }

    /// One event from the renderer.
    pub fn hear(&mut self, bytes: &[u8]) -> Result<(), Mistake> {
        if let Some(event) = self.tree.deliver(bytes)? {
            self.act(event).expect("the nodes are its own");
        }
        Ok(())
    }

    fn act(&mut self, event: Event) -> Result<(), Refused> {
        if let Event::Window(window) = event {
            return self.fit(window);
        }
        let (Some(scale), Some(parts)) = (self.scale(), &mut self.parts) else {
            return Ok(());
        };
        let tree = &mut self.tree;
        match event {
            Event::Back => self.done = true,
            Event::Tap(node) => {
                let mut made = parts.list.made();
                if let Some(row) = made.find(|&row| parts.list.row(row) == Some(node)) {
                    self.taps[row] += 1;
                    let line = tree.kids(node)[0];
                    let count = tree.kids(line)[1];
                    tree.set_content(count, scale.count(self.taps[row]))?;
                    tree.set_look(node, Some(scale.card(true)))?;
                }
            }
            Event::Scrolled { to, .. } => parts.list.scrolled(tree, to),
            Event::Typed { value, .. } => {
                tree.set_content(parts.hello, scale.text(hello(&value), 14.0, SOFT))?;
                self.name = value;
            }
            Event::Submit(_) => tree.set_focus(WINDOW)?,
            _ => {}
        }
        Ok(())
    }

    fn scale(&self) -> Option<Scale> {
        self.window.as_ref().map(|window| Scale {
            unit: window.unit,
            letters: window.unit * window.font_scale,
        })
    }

    /// The window is new or has changed. Letters of another size need new texts everywhere, so then all of it is made again.
    fn fit(&mut self, window: Window) -> Result<(), Refused> {
        let colors = if window.dark { DARK } else { LIGHT };
        self.tree.set_colors(colors.to_vec());
        let [left, top, right, bottom] = window.free_edges.map(|edge| edge as f32 / window.unit);
        let keyboard = window.keyboard as f32 / window.unit;
        let (start, end) = if window.right_to_left {
            (right, left)
        } else {
            (left, right)
        };
        let page = Values {
            pad: [
                [start + 16.0, end + 16.0],
                [top + 12.0, bottom.max(keyboard)],
            ],
            gap: 10.0,
            size: [Size::Fill(1.0); 2],
            ..Values::default()
        };
        let same = self
            .window
            .as_ref()
            .is_some_and(|old| old.unit == window.unit && old.font_scale == window.font_scale);
        self.window = Some(window);
        if let (true, Some(parts)) = (same, &self.parts) {
            return self.tree.set_values(parts.page, page);
        }
        if let Some(old) = self.parts.take() {
            self.tree.remove(old.page)?;
        }
        self.build(page)
    }

    fn build(&mut self, values: Values) -> Result<(), Refused> {
        let Some(scale) = self.scale() else {
            return Ok(());
        };
        let tree = &mut self.tree;
        tree.set_look(
            WINDOW,
            Some(Look {
                fill: PAGE,
                ..Look::default()
            }),
        )?;
        let page = add(tree, WINDOW, Kind::Column, values)?;
        let title = scale.text("10,000 rows".into(), 24.0, INK);
        let title = add_leaf(tree, page, title, Values::default())?;
        tree.set_says(
            title,
            Some(Says {
                role: Role::Heading,
                ..Says::default()
            }),
        )?;
        let around = Values {
            pad: [[14.0; 2], [12.0; 2]],
            ..Values::default()
        };
        let around = add(tree, page, Kind::Box, around)?;
        tree.set_look(
            around,
            Some(Look {
                pressed: None,
                ..scale.card(false)
            }),
        )?;
        let field = Input {
            value: self.name.clone(),
            hint: "Your name".into(),
            style: scale.style(16.0, INK),
            hint_color: SOFT,
            lines: 1,
            on: true,
            ..Input::default()
        };
        add_leaf(tree, around, Content::Input(field), Values::default())?;
        let hello = scale.text(hello(&self.name), 14.0, SOFT);
        let hello = add_leaf(tree, page, hello, Values::default())?;
        let rows = Values {
            gap: 8.0,
            size: [Size::Fill(1.0); 2],
            ..Values::default()
        };
        let rows = add(tree, page, Kind::Scroll { across: false }, rows)?;
        tree.set_hears(rows, hears::SCROLLING)?;
        let list = List::new(tree, rows, ROWS, (50.0 * scale.unit) as i32)?;
        self.parts = Some(Parts { page, hello, list });
        Ok(())
    }

    /// What has changed on the screen since the last time, as a block for the renderer.
    pub fn present(&mut self, phone: &mut dyn Measure) -> Result<Vec<u8>, Mistake> {
        if let (Some(scale), Some(parts)) = (self.scale(), &mut self.parts) {
            let taps = &self.taps;
            let make = &mut |tree: &mut Tree, row: usize, id: Id| {
                scale
                    .row(tree, row, id, taps[row])
                    .expect("the list has just made it");
            };
            parts.list.update(&mut self.tree, make, phone)?;
        }
        self.tree.present(phone)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Letters are half as wide as they are tall, and a line breaks anywhere.
    pub struct Ruler;

    impl Measure for Ruler {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            let size = |(width, text): (i32, Paragraph)| {
                let letters: usize = text.pieces.iter().map(|piece| piece.text.len()).sum();
                let line = text.style.size as i32;
                let all = letters as i32 * line / 2;
                if width < 0 || all <= width {
                    [all, line, line]
                } else {
                    [width, line * (all / width.max(1) + 1), line]
                }
            };
            let answers: Vec<_> = read_questions(questions)
                .unwrap()
                .into_iter()
                .map(size)
                .collect();
            write_answers(&answers)
        }
    }

    /// The bytes of a phone's window, 1080 x 2400 with 2.5 pixels for a unit.
    pub fn window() -> Vec<u8> {
        let ints = |ints: &[i32]| ints.iter().flat_map(|int| int.to_le_bytes()).collect();
        let bytes: [Vec<u8>; 6] = [
            vec![9],
            ints(&[1080, 2400]),
            2.5f32.to_le_bytes().to_vec(),
            1f32.to_le_bytes().to_vec(),
            ints(&[0, 100, 0, 60, 0]),
            vec![0; 3],
        ];
        bytes.concat()
    }

    fn open() -> (Demo, Screen) {
        let (mut demo, mut screen) = (Demo::new(), Screen::new());
        hear(&mut demo, &mut screen, &window());
        (demo, screen)
    }

    /// Gives how many bytes the event changed.
    fn hear(demo: &mut Demo, screen: &mut Screen, event: &[u8]) -> usize {
        demo.hear(event).unwrap();
        let block = demo.present(&mut Ruler).unwrap();
        screen.apply(&block).unwrap();
        block.len()
    }

    fn event(kind: u8, node: Id, rest: &[u8]) -> Vec<u8> {
        [&[kind], &node.to_le_bytes()[..], rest].concat()
    }

    /// The part of this sort whose text or whose inside has this.
    fn find(screen: &Screen, part: u8, text: &str) -> Id {
        let has = |id: Id| {
            let mut left = vec![id];
            while let Some(id) = left.pop() {
                if format!("{:?}", screen.nodes[&id].content).contains(&format!("{text:?}")) {
                    return true;
                }
                left.extend(&screen.nodes[&id].kids);
            }
            false
        };
        // The one that is furthest inside comes last.
        let mut found = None;
        let mut left = vec![WINDOW];
        while let Some(id) = left.pop() {
            if screen.nodes[&id].part == part && has(id) {
                found = Some(id);
            }
            left.extend(&screen.nodes[&id].kids);
        }
        found.unwrap_or_else(|| panic!("no {text:?} in\n{screen}"))
    }

    #[test]
    fn a_tap_changes_one_row() {
        let (mut demo, mut screen) = open();
        let card = find(&screen, 1, "Row 3");
        let first = hear(&mut demo, &mut screen, &event(1, card, &[]));
        let second = hear(&mut demo, &mut screen, &event(1, card, &[]));
        find(&screen, 1, "2 taps");
        println!("the first tap on a row is {first} bytes, and the next one {second}");
        assert!(first < 400 && second < 200, "{first} {second}");
        assert_eq!(
            screen.to_string().matches("not yet").count() + 1,
            demo.made()
        );
    }

    #[test]
    fn only_rows_near_the_screen_exist() {
        let (mut demo, mut screen) = open();
        assert!(demo.made() < 60, "{}", demo.made());
        let list = find(&screen, 6, "Row 1");
        let old = find(&screen, 1, "Row 1");
        // Far away, then to the end, and back to a row that was tapped.
        hear(&mut demo, &mut screen, &event(1, old, &[]));
        for row in [5000, 9_999, 0] {
            let to = row * 133;
            screen.nodes.get_mut(&list).unwrap().scrolled = [0, to];
            let place = [0i32.to_le_bytes(), to.to_le_bytes()].concat();
            hear(&mut demo, &mut screen, &event(4, list, &place));
            assert!(demo.made() < 60);
            assert!(screen.nodes.len() < 400);
        }
        find(&screen, 1, "1 tap");
        // The first row has another number now, and a tap for the old one is too late.
        assert!(!screen.nodes.contains_key(&old));
        assert_eq!(hear(&mut demo, &mut screen, &event(1, old, &[])), 0);
    }

    #[test]
    fn typing_shows_and_survives_larger_letters() {
        let (mut demo, mut screen) = open();
        let field = find(&screen, 5, "Your name");
        let typed = [&1u32.to_le_bytes()[..], &3u32.to_le_bytes(), b"Ada"].concat();
        hear(&mut demo, &mut screen, &event(5, field, &typed));
        find(&screen, 2, "Hello, Ada");
        let mut larger = window();
        larger[13..17].copy_from_slice(&1.5f32.to_le_bytes());
        hear(&mut demo, &mut screen, &larger);
        find(&screen, 5, "Ada");
        find(&screen, 2, "Hello, Ada");
        assert!(!screen.nodes.contains_key(&field));
    }

    impl Demo {
        fn made(&self) -> usize {
            self.parts.as_ref().unwrap().list.made().len()
        }
    }
}

use super::wire::Wire;
use super::write::change;
use super::*;

/// SplitMix64. The same seed always gives the same test.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

/// Measures as if every letter were 10 wide and every line 20 tall. Lines break between words, and inside one that is
/// too long.
#[derive(Default)]
struct Ruler {
    calls: usize,
    questions: usize,
}

impl Ruler {
    fn measure(&mut self, block: &[u8]) -> Vec<u8> {
        self.calls += 1;
        let answers: Vec<[i32; 4]> = read_questions(block)
            .unwrap()
            .iter()
            .map(|(width, paragraph)| {
                self.questions += 1;
                let text: String = paragraph
                    .pieces
                    .iter()
                    .map(|piece| piece.text.as_str())
                    .collect();
                if *width == -2 {
                    let mut widest = 0i32;
                    let mut current = 0usize;
                    for piece in &paragraph.pieces {
                        if let Some(picture) = &piece.picture {
                            widest = widest.max(current as i32 * 10);
                            current = 0;
                            widest = widest.max(picture.width.ceil().max(1.0) as i32);
                        } else {
                            for ch in piece.text.chars() {
                                if ch.is_whitespace() {
                                    widest = widest.max(current as i32 * 10);
                                    current = 0;
                                } else {
                                    current += 1;
                                }
                            }
                        }
                    }
                    widest = widest.max(current as i32 * 10);
                    return [widest, 0, 0, 0];
                }
                let fits = if *width < 0 {
                    usize::MAX
                } else {
                    (*width as usize / 10).max(1)
                };
                let (mut lines, mut line, mut widest) = (1, 0, 0);
                for word in text.split(' ') {
                    let mut word = word.chars().count();
                    if line > 0 && line + 1 + word > fits {
                        lines += 1;
                        line = 0;
                    }
                    line += usize::from(line > 0);
                    while line + word > fits {
                        word -= fits - line;
                        widest = widest.max(fits);
                        lines += 1;
                        line = 0;
                    }
                    line += word;
                    widest = widest.max(line);
                }
                if paragraph.lines > 0 {
                    lines = lines.min(i32::from(paragraph.lines));
                }
                [widest as i32 * 10, lines * 20, 15, lines]
            })
            .collect();
        write_answers(&answers)
    }
}

impl Measure for Ruler {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        self.measure(questions)
    }

    fn place(&mut self, _node: Id, down: bool, area: Area) -> Option<Placed> {
        Some(steps(down, &area))
    }
}

/// Every answer about a text is damaged.
struct Broken;

impl Measure for Broken {
    fn measure(&mut self, _questions: &[u8]) -> Vec<u8> {
        vec![0]
    }

    fn place(&mut self, _node: Id, down: bool, area: Area) -> Option<Placed> {
        Some(steps(down, &area))
    }
}

/// A layout from outside that uses all that it's told: each part starts below the last one and a bit further in.
fn steps(down: bool, area: &Area) -> Placed {
    let count = area.parts.len() as f64;
    let mut placed = Placed::default();
    let mut end = 0.0;
    for (i, part) in area.parts.iter().enumerate() {
        let room = area.room.unwrap_or(part.wants);
        let size = if part.fills {
            room / count
        } else if part.part > 0.0 {
            room * part.part
        } else if part.bends && i % 3 == 2 {
            room
        } else {
            part.wants.min(room.max(part.least))
        };
        let at = if down {
            end + (part.base / 4.0).min(part.size) + part.at / 8.0
        } else {
            i as f64 * area.gap
        };
        end = at + size;
        placed.parts.push([at, size]);
    }
    placed
}

fn words(text: &str) -> Content {
    Content::Text(Paragraph {
        pieces: vec![Piece {
            text: text.into(),
            ..Piece::default()
        }],
        ..Paragraph::default()
    })
}

fn window(width: i32, height: i32) -> Tree {
    let mut tree = Tree::new();
    tree.set_window(width, height, 1.0, false);
    tree
}

fn put(tree: &mut Tree, parent: Id, kind: Kind, values: Values) -> Id {
    let id = tree.add(kind);
    tree.set_values(id, values).unwrap();
    tree.insert(parent, usize::MAX, id).unwrap();
    id
}

fn put_leaf(tree: &mut Tree, parent: Id, content: Content, values: Values) -> Id {
    let id = tree.add_leaf(content);
    tree.set_values(id, values).unwrap();
    tree.insert(parent, usize::MAX, id).unwrap();
    id
}

fn put_text(tree: &mut Tree, parent: Id, text: &str) -> Id {
    put_leaf(tree, parent, words(text), Values::default())
}

fn sized(width: Size, height: Size) -> Values {
    Values {
        size: [width, height],
        ..Values::default()
    }
}

fn padded(pad: f32, gap: f32) -> Values {
    Values {
        pad: [[pad; 2]; 2],
        gap,
        ..Values::default()
    }
}

fn lay_out(tree: &mut Tree) {
    tree.layout(&mut |block: &[u8]| Ruler::default().measure(block))
        .unwrap();
}

/// x, y, width, height in the parent.
fn place(tree: &Tree, id: Id) -> [i32; 4] {
    let ([x, y], [width, height]) = (tree.at(id).unwrap(), tree.size(id).unwrap());
    [x, y, width, height]
}

const FILL: Size = Size::Fill(1.0);
const DOWN: Kind = Kind::Scroll { across: false };

/// The attendance screen of docs/examples: rows that scroll, and a button that stays below them.
#[test]
fn a_screen_of_the_spec() {
    let mut tree = window(400, 600);
    let mut screen = padded(16.0, 12.0);
    screen.size[Y] = FILL;
    let screen = put(&mut tree, WINDOW, Kind::Column, screen);
    let list = put(
        &mut tree,
        screen,
        DOWN,
        Values {
            gap: 12.0,
            ..sized(Size::Fit, FILL)
        },
    );
    let mut cards = Vec::new();
    for _ in 0..9 {
        let card = put(&mut tree, list, Kind::Box, padded(16.0, 8.0));
        let title = put_text(&mut tree, card, "Introduction to the Theory of Computation");
        let row = put(
            &mut tree,
            card,
            Kind::Row,
            Values {
                justify: Justify::Between,
                ..Values::default()
            },
        );
        let (left, right) = (
            put_text(&mut tree, row, "9 of 10"),
            put_text(&mut tree, row, "Can skip 2"),
        );
        cards.push((card, title, row, left, right));
    }
    let button = put(
        &mut tree,
        screen,
        Kind::Box,
        Values {
            align: Some(Align::Centre),
            ..padded(12.0, 0.0)
        },
    );
    let label = put_text(&mut tree, button, "Refresh");
    lay_out(&mut tree);

    assert_eq!(place(&tree, screen), [0, 0, 400, 600]);
    assert_eq!(place(&tree, button), [16, 540, 368, 44]);
    assert_eq!(place(&tree, label), [149, 12, 70, 20]);
    assert_eq!(place(&tree, list), [16, 16, 368, 512]);
    let (card, title, row, left, right) = cards[1];
    assert_eq!(place(&tree, card), [0, 112, 368, 100]);
    assert_eq!(place(&tree, title), [16, 16, 336, 40], "a long title wraps");
    assert_eq!(place(&tree, row), [16, 64, 336, 20]);
    assert_eq!(place(&tree, left), [0, 0, 70, 20]);
    assert_eq!(place(&tree, right), [236, 0, 100, 20]);
    assert_eq!(tree.nodes[slot(list)].inside, [368, 9 * 100 + 8 * 12]);
}

#[test]
fn a_long_text_gives_way_and_a_short_one_stays_whole() {
    let mut tree = window(300, 600);
    let row = put(
        &mut tree,
        WINDOW,
        Kind::Row,
        Values {
            gap: 10.0,
            ..Values::default()
        },
    );
    let icon = put_leaf(
        &mut tree,
        row,
        Content::Canvas(Vec::new()),
        sized(Size::Fixed(24.0), Size::Fixed(24.0)),
    );
    let title = put_text(&mut tree, row, "Data structures and algorithms");
    let percent = put_text(&mut tree, row, "82%");
    lay_out(&mut tree);
    assert_eq!(place(&tree, icon), [0, 8, 24, 24]);
    assert_eq!(place(&tree, title), [34, 0, 226, 40]);
    assert_eq!(place(&tree, percent), [270, 10, 30, 20]);

    // One that takes what is left leaves the others whole, but doesn't vanish next to a very long one.
    tree.set_values(title, sized(FILL, Size::Fit)).unwrap();
    lay_out(&mut tree);
    assert_eq!(place(&tree, title), [34, 0, 226, 40]);
    tree.set_content(title, words("Name")).unwrap();
    tree.set_content(
        percent,
        words("somebody with a very long address at example"),
    )
    .unwrap();
    lay_out(&mut tree);
    assert_eq!(tree.size(title).unwrap()[X], 40);
    assert_eq!(tree.size(percent).unwrap()[X], 300 - 24 - 20 - 40);
}

#[test]
fn shares_parts_and_limits() {
    let mut tree = window(400, 600);
    let row = put(
        &mut tree,
        WINDOW,
        Kind::Row,
        Values {
            gap: 10.0,
            ..sized(Size::Fit, Size::Fixed(50.0))
        },
    );
    let half = put(&mut tree, row, Kind::Box, sized(Size::Part(0.5), FILL));
    let one = put(
        &mut tree,
        row,
        Kind::Box,
        sized(Size::Fill(1.0), Size::Part(0.5)),
    );
    let two = put(
        &mut tree,
        row,
        Kind::Box,
        Values {
            largest: [90.0; 2],
            ..sized(Size::Fill(2.0), FILL)
        },
    );
    lay_out(&mut tree);
    // Half of what the gaps leave. The third stops at its limit, and the second gets the rest.
    assert_eq!(place(&tree, half), [0, 0, 190, 50]);
    assert_eq!(place(&tree, one), [200, 13, 100, 25]);
    assert_eq!(place(&tree, two), [310, 0, 90, 50]);

    // Something that takes what is left, in a parent that is as large as what is inside: both are as wide as the wider.
    let holder = put(
        &mut tree,
        WINDOW,
        Kind::Column,
        Values {
            align: Some(Align::Start),
            ..Values::default()
        },
    );
    let dialog = put(&mut tree, holder, Kind::Row, Values::default());
    let (yes, no) = (
        put_text(&mut tree, dialog, "OK"),
        put_text(&mut tree, dialog, "Not now"),
    );
    tree.set_values(yes, sized(FILL, Size::Fit)).unwrap();
    tree.set_values(no, sized(FILL, Size::Fit)).unwrap();
    lay_out(&mut tree);
    assert_eq!(place(&tree, yes), [0, 0, 70, 20]);
    assert_eq!(place(&tree, no), [70, 0, 70, 20]);
    assert_eq!(place(&tree, dialog), [0, 0, 140, 20]);
}

#[test]
fn stack_grid_space_and_pictures() {
    let mut tree = window(400, 600);
    let stack = put(
        &mut tree,
        WINDOW,
        Kind::Stack,
        Values {
            align: Some(Align::End),
            justify: Justify::End,
            ..sized(FILL, FILL)
        },
    );
    let toast = put_text(&mut tree, stack, "Saved");
    let grid = put(
        &mut tree,
        WINDOW,
        Kind::Grid(Columns::Smallest(120.0)),
        Values {
            gap: 10.0,
            ..Values::default()
        },
    );
    let cells: Vec<Id> = (0..4)
        .map(|i| put_text(&mut tree, grid, ["a", "b c", "d", "e"][i]))
        .collect();
    let row = put(&mut tree, WINDOW, Kind::Row, Values::default());
    let left = put_text(&mut tree, row, "left");
    put(&mut tree, row, Kind::Space, Values::default());
    let right = put_text(&mut tree, row, "right");
    let column = put(&mut tree, WINDOW, Kind::Column, Values::default());
    let source = || Content::Image {
        source: "a.png".into(),
        fit: Fit::Fit,
        tint: Color::None,
        corners: [0.0; 4],
    };
    let photo = put_leaf(&mut tree, column, source(), Values::default());
    let small = put_leaf(
        &mut tree,
        column,
        source(),
        sized(Size::Fit, Size::Fixed(30.0)),
    );
    tree.set_own_size(photo, [800, 600]).unwrap();
    tree.set_own_size(small, [800, 600]).unwrap();
    lay_out(&mut tree);
    assert_eq!(place(&tree, toast), [350, 580, 50, 20]);
    let grid: Vec<_> = cells.iter().map(|&cell| place(&tree, cell)).collect();
    assert_eq!(
        grid,
        [
            [0, 0, 127, 20],
            [137, 0, 126, 20],
            [273, 0, 127, 20],
            [0, 30, 127, 20]
        ]
    );
    assert_eq!(
        (tree.at(left).unwrap()[X], tree.at(right).unwrap()[X]),
        (0, 350)
    );
    assert_eq!(
        place(&tree, photo),
        [0, 0, 400, 300],
        "a picture keeps its shape"
    );
    assert_eq!(place(&tree, small), [0, 300, 40, 30]);
}

#[test]
fn neighbours_touch_and_right_to_left_mirrors() {
    for right_to_left in [false, true] {
        for width in 90..130 {
            let mut tree = Tree::new();
            tree.set_window(width, 100, 2.625, right_to_left);
            let row = put(
                &mut tree,
                WINDOW,
                Kind::Row,
                Values {
                    pad: [[3.0, 1.0], [0.0; 2]],
                    ..Values::default()
                },
            );
            let kids: Vec<Id> = (0..7)
                .map(|_| put(&mut tree, row, Kind::Box, sized(FILL, FILL)))
                .collect();
            lay_out(&mut tree);
            let mut places: Vec<_> = kids.iter().map(|&kid| place(&tree, kid)).collect();
            if right_to_left {
                places.reverse();
            }
            // 3 and 1 units are 8 and 3 pixels.
            let (left, right) = if right_to_left { (3, 8) } else { (8, 3) };
            assert_eq!(places[0][0], left);
            assert_eq!(places[6][0] + places[6][2], width - right);
            for two in places.windows(2) {
                assert_eq!(two[0][0] + two[0][2], two[1][0]);
                assert!((two[0][2] - two[1][2]).abs() <= 1);
            }
        }
    }
}

#[test]
fn a_scroll_is_as_large_inside_as_its_children() {
    let mut tree = window(300, 200);
    let scroll = |tree: &mut Tree| {
        let values = Values {
            gap: 10.0,
            ..padded(5.0, 10.0)
        };
        let across = put(tree, WINDOW, Kind::Scroll { across: true }, values);
        let kids = [0; 3].map(|_| put(tree, across, Kind::Box, sized(Size::Part(0.8), FILL)));
        (across, kids)
    };
    let (across, kids) = scroll(&mut tree);
    let text = put_text(&mut tree, kids[0], "words in a card");
    let mut screen = Screen::new();
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    // 0.8 of 300 - 10.
    assert_eq!(place(&tree, kids[1]), [247, 5, 232, 20]);
    assert_eq!(tree.size(text).unwrap(), [232, 20]);
    assert_eq!(
        screen.nodes[&across].scroll,
        Some((true, true, false, [726, 30]))
    );
    assert_eq!(screen.nodes[&across].scrolled, [0, 0]);

    // From right to left the start is at the right, and it stays there when more comes.
    let (mut tree, mut screen) = (Tree::new(), Screen::new());
    tree.set_window(300, 200, 1.0, true);
    let (across, _) = scroll(&mut tree);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&across].scrolled, [726 - 300, 0]);
    let more = put(
        &mut tree,
        across,
        Kind::Box,
        sized(Size::Fixed(100.0), FILL),
    );
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(place(&tree, more)[0], 5);
    assert_eq!(screen.nodes[&across].scrolled, [836 - 300, 0]);

    // One that left the screen and comes back is a new one for the renderer.
    let away = tree.add(Kind::Column);
    tree.insert(away, 0, across).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes.contains_key(&across));
    tree.insert(WINDOW, 0, across).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&across].scrolled, [836 - 300, 0]);
    check_screen(&tree, &screen);
}

/// A header follows the list below it, a card its own finger, and a pager stops at its pages.
#[test]
fn what_follows_and_where_it_rests() {
    for right_to_left in [false, true] {
        let mut tree = Tree::new();
        tree.set_window(300, 400, 2.0, right_to_left);
        let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
        let header = put(
            &mut tree,
            WINDOW,
            Kind::Column,
            sized(FILL, Size::Fixed(20.0)),
        );
        let list = put(
            &mut tree,
            WINDOW,
            Kind::Scroll { across: false },
            sized(FILL, FILL),
        );
        let pager = put(
            &mut tree,
            WINDOW,
            Kind::Scroll { across: true },
            sized(FILL, Size::Fixed(50.0)),
        );
        let pages = [0; 3].map(|_| {
            put(
                &mut tree,
                pager,
                Kind::Box,
                sized(Size::Part(1.0), Size::Fixed(50.0)),
            )
        });
        let card = put(&mut tree, WINDOW, Kind::Box, sized(FILL, Size::Fixed(9.0)));
        let fades = |along| Follow {
            what: Changes::Opacity,
            along,
            again: false,
            points: vec![[120.0, 0.0], [0.0, 1.0]],
        };
        tree.set_follows(header, vec![fades(Along::Scroll(list))])
            .unwrap();
        tree.set_hears(card, hears::DRAG_ACROSS).unwrap();
        tree.set_follows(card, vec![fades(Along::FingerAcross(card))])
            .unwrap();
        let rest = |places, at| {
            Some(Rest {
                places,
                at,
                tick: false,
                settle: 0,
            })
        };
        tree.set_places(card, rest(Places::At(vec![0.0, 80.0]), 1))
            .unwrap();
        tree.set_places(pager, rest(Places::Children, 1)).unwrap();
        // A scroll follows nothing, and the window rests nowhere.
        assert!(tree.set_follows(list, vec![]).is_err());
        assert!(tree.set_places(WINDOW, None).is_err());
        assert!(tree.set_places(card, rest(Places::Children, 0)).is_err());

        let mut screen = Screen::new();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        check_screen(&tree, &screen);
        // The points are in order, and a box without a look exists because of them.
        let follow = &screen.nodes[&header].follows[0];
        assert_eq!(follow.points, [[0.0, 1.0], [120.0, 0.0]]);
        assert_eq!(
            screen.nodes[&pager].rest,
            Some((vec![0.0, 300.0, 600.0], 1))
        );
        // The second place is on the left where reading goes from right to left.
        let card_rests = if right_to_left {
            (vec![-80.0, 0.0], 0)
        } else {
            (vec![0.0, 80.0], 1)
        };
        assert_eq!(screen.nodes[&card].rest, Some(card_rests));

        let rests =
            |node: Id, place: u16| [&[11][..], &node.to_le_bytes(), &place.to_le_bytes()].concat();
        // The last page is all the way to the left there.
        let (raw, page) = if right_to_left { (0, 2) } else { (2, 2) };
        let told = tree.deliver(&rests(pager, raw)).unwrap();
        assert_eq!(
            told,
            Some(Event::Rests {
                node: pager,
                place: page
            })
        );
        // The renderer is there already, and nothing has to be said.
        tree.set_places(pager, rest(Places::Children, 2)).unwrap();
        assert!(tree.present(ruler).unwrap().is_empty());
        assert_eq!(tree.deliver(&rests(pager, 9)), Ok(None));
        // One that never got a place can't say this.
        assert_eq!(tree.deliver(&rests(list, 0)), Ok(None));

        // Another width moves all places.
        tree.remove(pages[0]).unwrap();
        tree.set_window(200, 400, 2.0, right_to_left);
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        check_screen(&tree, &screen);
        let (places, _) = screen.nodes[&pager].rest.clone().unwrap();
        assert_eq!(places, [0.0, 200.0]);

        // What was followed leaves, and comes back.
        let away = tree.add(Kind::Column);
        tree.insert(away, 0, list).unwrap();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        assert!(screen.nodes[&header].follows.is_empty());
        tree.insert(WINDOW, 1, list).unwrap();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        assert_eq!(screen.nodes[&header].follows.len(), 1);
        tree.set_follows(header, vec![]).unwrap();
        tree.set_places(card, None).unwrap();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        check_screen(&tree, &screen);
        assert_eq!(screen.nodes[&card].rest, None);
        tree.begin_again();
        let mut other = Screen::new();
        other.apply(&tree.present(ruler).unwrap()).unwrap();
        check_screen(&tree, &other);
    }
}

/// The one before says where its scrolls are, also those that nobody hears.
#[test]
fn another_renderer_goes_on_where_the_last_one_was() {
    for right_to_left in [false, true] {
        let mut tree = Tree::new();
        tree.set_window(300, 200, 1.0, right_to_left);
        tree.set_colors(vec![1, 2, 3]);
        tree.set_motions(vec![QUICK]);
        let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
        let tall = put(
            &mut tree,
            WINDOW,
            Kind::Scroll { across: false },
            sized(FILL, Size::Fixed(90.0)),
        );
        put(&mut tree, tall, Kind::Box, sized(FILL, Size::Fixed(900.0)));
        let wide = put(
            &mut tree,
            WINDOW,
            Kind::Scroll { across: true },
            sized(FILL, Size::Fixed(50.0)),
        );
        put(&mut tree, wide, Kind::Box, sized(Size::Fixed(900.0), FILL));
        let input = Content::Input(Input {
            value: "ada".into(),
            ..Input::default()
        });
        let field = put_leaf(&mut tree, WINDOW, input, sized(FILL, Size::Fixed(20.0)));
        let ways = Ways {
            enter: Way::Fade,
            exit: Way::Fade,
            motion: 1,
        };
        let card = put(&mut tree, WINDOW, Kind::Box, sized(FILL, FILL));
        tree.set_ways(card, ways).unwrap();
        tree.comes(card).unwrap();
        let mut screen = Screen::new();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();

        let scrolled = |id: Id, x: i32, y: i32| {
            let mut event = vec![4];
            event.extend(id.to_le_bytes());
            event.extend(x.to_le_bytes());
            event.extend(y.to_le_bytes());
            event
        };
        assert_eq!(tree.deliver(&scrolled(tall, 0, 333)), Ok(None));
        assert_eq!(tree.deliver(&scrolled(wide, 111, 0)), Ok(None));
        let typed = [
            &[5][..],
            &field.to_le_bytes(),
            &1u32.to_le_bytes(),
            &4u32.to_le_bytes(),
            b"ada!",
        ];
        tree.deliver(&typed.concat()).unwrap();
        let focus = [&[7][..], &field.to_le_bytes(), &[1]];
        tree.deliver(&focus.concat()).unwrap();
        // One that is on its way out isn't seen again.
        tree.goes(card).unwrap();
        tree.remove(card).unwrap();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        assert!(screen.nodes.contains_key(&card));

        for _ in 0..2 {
            tree.begin_again();
            // Something late from the renderer before.
            assert_eq!(tree.deliver(&scrolled(tall, 0, 1)), Ok(None));
            let mut screen = Screen::new();
            screen.apply(&tree.present(ruler).unwrap()).unwrap();
            check_screen(&tree, &screen);
            assert_eq!(screen.colors, [1, 2, 3]);
            assert_eq!(screen.motions, [QUICK]);
            assert_eq!(screen.nodes[&tall].scrolled, [0, 333]);
            assert_eq!(screen.nodes[&wide].scrolled, [111, 0]);
            assert_eq!(screen.focus, field);
            let Some(Content::Input(input)) = &screen.nodes[&field].content else {
                panic!("a field stays one");
            };
            assert_eq!((input.run, &*input.value), (1, "ada!"));
            assert!(tree.present(ruler).unwrap().is_empty());
            // It says so itself after its first frame.
            tree.deliver(&scrolled(tall, 0, 333)).unwrap();
            tree.deliver(&scrolled(wide, 111, 0)).unwrap();
        }
    }
}

/// The keyboard closes with the last field, and stays when another one takes over.
#[test]
fn a_field_that_leaves_takes_the_keyboard_along() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let field = |tree: &mut Tree| {
        let page = put(tree, WINDOW, Kind::Column, Values::default());
        let input = Content::Input(Input::default());
        (page, put_leaf(tree, page, input, Values::default()))
    };
    let typing = |tree: &mut Tree, id: Id| {
        let event = [&[7][..], &id.to_le_bytes(), &[1]].concat();
        tree.deliver(&event).unwrap();
    };
    let mut screen = Screen::new();
    let (first, one) = field(&mut tree);
    tree.set_focus(one).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    typing(&mut tree, one);

    let (second, two) = field(&mut tree);
    tree.remove(first).unwrap();
    tree.set_focus(two).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.focus, two);
    typing(&mut tree, two);

    // Something else goes, and the field stays.
    let (third, _) = field(&mut tree);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    tree.remove(third).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.focus, two);

    let away = tree.add(Kind::Column);
    tree.insert(away, 0, second).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.focus, WINDOW);
    assert!(tree.present(ruler).unwrap().is_empty());
}

/// A page with a field can come just before Android makes the activity anew. Then the old renderer never says that the field has the keyboard.
#[test]
fn a_field_keeps_the_keyboard_that_no_renderer_has_confirmed() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let input = Content::Input(Input::default());
    let field = put_leaf(&mut tree, WINDOW, input, Values::default());
    tree.set_focus(field).unwrap();
    tree.present(ruler).unwrap();

    tree.begin_again();
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.focus, field);

    // Taken away again, it stays away.
    tree.set_focus(WINDOW).unwrap();
    tree.present(ruler).unwrap();
    tree.begin_again();
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.focus, WINDOW);
}

#[test]
fn texts_are_asked_for_together_and_remembered() {
    let mut tree = window(200, 2000);
    let mut ruler = Ruler::default();
    let column = put(&mut tree, WINDOW, Kind::Column, Values::default());
    let mut rows = Vec::new();
    for i in 0..100 {
        let row = put(&mut tree, column, Kind::Row, Values::default());
        rows.push(put_text(
            &mut tree,
            row,
            &format!("a long text that wraps {i}"),
        ));
        put_text(&mut tree, row, "Present");
    }
    tree.layout(&mut |block: &[u8]| ruler.measure(block))
        .unwrap();
    // How wide all want to be, with "Present" only once, and then how tall the long ones are.
    assert_eq!((ruler.calls, ruler.questions), (2, 201));
    tree.set_content(rows[3], words("a long text that wraps 4"))
        .unwrap();
    tree.set_window(200, 1000, 1.0, true);
    tree.layout(&mut |block: &[u8]| ruler.measure(block))
        .unwrap();
    assert_eq!((ruler.calls, ruler.questions), (2, 201));
    // An answer that can't be right is an error, and the next try starts again.
    tree.set_content(rows[3], words("new")).unwrap();
    assert!(tree.layout(&mut |_: &[u8]| vec![0; 11]).is_err());
    assert!(
        tree.layout(&mut |_: &[u8]| write_answers(&[[-1, 0, 0, 0]]))
            .is_err()
    );
    tree.layout(&mut |block: &[u8]| ruler.measure(block))
        .unwrap();
    assert_eq!(tree.size(rows[3]).unwrap(), [30, 20]);
}

/// Rows of 8 nodes, all of them in the tree. Gives their titles and the scroll.
fn many_rows(count: usize) -> (Tree, Vec<Id>, Id) {
    let mut tree = window(1080, 2400);
    let scroll = put(
        &mut tree,
        WINDOW,
        DOWN,
        Values {
            gap: 12.0,
            ..sized(FILL, FILL)
        },
    );
    let mut titles = Vec::new();
    for i in 0..count {
        titles.push(row_of_eight(&mut tree, scroll, i));
    }
    (tree, titles, scroll)
}

/// A card as in the attendance example. Gives its title.
fn row_of_eight(tree: &mut Tree, parent: Id, i: usize) -> Id {
    let card = put(tree, parent, Kind::Box, padded(16.0, 8.0));
    tree.set_look(
        card,
        Some(Look {
            fill: Color::Named(1),
            ..Look::default()
        }),
    )
    .unwrap();
    tree.set_hears(card, 1).unwrap();
    let title = put_text(
        tree,
        card,
        &format!(
            "Course {i} with a name that is rather long, so that it needs two lines or even three of them, as {i} does"
        ),
    );
    put_text(tree, card, &format!("Faculty {i}"));
    let row = put(
        tree,
        card,
        Kind::Row,
        Values {
            justify: Justify::Between,
            ..Values::default()
        },
    );
    put_text(tree, row, &format!("{} of {}", i % 40, i % 40 + 7));
    let right = put(
        tree,
        row,
        Kind::Row,
        Values {
            gap: 4.0,
            ..Values::default()
        },
    );
    put_leaf(
        tree,
        right,
        Content::Canvas(Vec::new()),
        sized(Size::Fixed(16.0), Size::Fixed(16.0)),
    );
    put_text(tree, right, ["Can skip 2", "Don't skip", "Attend 3"][i % 3]);
    title
}

#[test]
fn one_new_text_works_out_only_its_own_row() {
    let (mut tree, titles, _) = many_rows(1000);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let all = tree.visited();
    assert!(all > 8000);
    // As tall as before: the text, its card, the scroll and the window, once for each of the 6 passes.
    tree.set_content(titles[500], words("Course ABC with a name that is rather long, so that it needs two lines or even three of them, as DEF does")).unwrap();
    let block = tree.present(ruler).unwrap();
    assert!(
        tree.visited() - all <= 4 * 6,
        "{} visits",
        tree.visited() - all
    );
    screen.apply(&block).unwrap();
    assert_eq!(
        block[..6],
        [&[1, change::TEXT][..], &titles[500].to_le_bytes()].concat()
    );
    // Shorter: the rows below only get a new place. `all` counts them once, for writing it.
    let (before, changes) = (tree.visited(), screen.changes);
    tree.set_content(titles[500], words("Short")).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(tree.visited() - before <= 4 * 6 + 499 + 7);
    // The text and its place, the card, what is below it in the card, the inside of the scroll, and the rows below.
    assert_eq!(screen.changes - changes, 2 + 1 + 4 + 1 + 499);
    check_screen(&tree, &screen);
    // Nothing new costs nothing.
    let before = tree.visited();
    tree.set_content(titles[500], words("Short")).unwrap();
    assert_eq!(tree.present(ruler).unwrap(), Vec::<u8>::new());
    assert!(tree.visited() - before <= 1);
}

#[test]
fn what_lies_on_the_window_keeps_clear_of_the_bars() {
    let mut tree = window(200, 400);
    let page = put(
        &mut tree,
        WINDOW,
        Kind::Column,
        Values {
            pad: [[10.0; 2]; 2],
            ..sized(FILL, FILL)
        },
    );
    let inside = put(&mut tree, page, Kind::Column, sized(FILL, FILL));
    lay_out(&mut tree);
    assert_eq!(place(&tree, inside), [10, 10, 180, 380]);
    tree.set_covered([1, 20, 3, 40]);
    lay_out(&mut tree);
    // Its colour goes on behind the bars.
    assert_eq!(place(&tree, page), [0, 0, 200, 400]);
    assert_eq!(place(&tree, inside), [11, 30, 176, 320]);
    // The bars stay where they are when the language goes the other way.
    tree.set_window(200, 400, 1.0, true);
    lay_out(&mut tree);
    assert_eq!(place(&tree, inside), [11, 30, 176, 320]);
    // Only what is right on the window makes room, also when it was elsewhere before.
    tree.insert(WINDOW, 1, inside).unwrap();
    let deep = put(&mut tree, inside, Kind::Column, sized(FILL, FILL));
    lay_out(&mut tree);
    assert_eq!(place(&tree, inside), [0, 0, 200, 400]);
    assert_eq!(place(&tree, deep), [1, 20, 196, 340]);
    tree.insert(page, 0, inside).unwrap();
    lay_out(&mut tree);
    assert_eq!(place(&tree, deep), [0, 0, 176, 320]);
    // The keyboard is an event like any other, and so is damage.
    tree.set_covered([-5, 0, 0, i32::MAX]);
    lay_out(&mut tree);
    assert_eq!(place(&tree, deep)[3], 0);
}

#[test]
fn the_one_part_that_fills_a_page_goes_on_behind_the_bars() {
    let mut tree = Tree::new();
    tree.set_window(200, 400, 1.0, false);
    tree.set_covered([0, 20, 0, 40]);
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    let sky = put(&mut tree, page, Kind::Stack, sized(FILL, FILL));
    let inside = put(&mut tree, sky, Kind::Column, sized(FILL, FILL));
    let clear = |tree: &mut Tree, sky_is: [i32; 4]| {
        lay_out(tree);
        assert_eq!(place(tree, page), [0, 0, 200, 400]);
        assert_eq!(place(tree, sky), sky_is);
        // Wherever its colour ends, what is in it stands on the same place of the window.
        let [_, y, _, height] = place(tree, inside);
        assert_eq!([sky_is[1] + y, height], [20, 340]);
    };
    let (whole, less) = ([0, 0, 200, 400], [0, 20, 200, 340]);
    clear(&mut tree, less);
    assert_eq!(tree.behind_bars(), None);
    let blue = Look {
        fill: Color::Is(0xff00_00ff),
        ..Look::default()
    };
    tree.set_look(sky, Some(blue.clone())).unwrap();
    clear(&mut tree, whole);
    assert_eq!(tree.behind_bars(), Some(Color::Is(0xff00_00ff)));
    // Round corners would show what is behind it, and so would another part.
    let round = Look {
        corners: [8.0; 4],
        ..blue.clone()
    };
    tree.set_look(sky, Some(round)).unwrap();
    clear(&mut tree, less);
    tree.set_look(sky, Some(blue)).unwrap();
    clear(&mut tree, whole);
    let other = put(&mut tree, page, Kind::Column, sized(Size::Fit, Size::Fit));
    clear(&mut tree, less);
    tree.remove(other).unwrap();
    clear(&mut tree, whole);
    tree.set_values(
        page,
        Values {
            align: Some(Align::Centre),
            ..sized(FILL, FILL)
        },
    )
    .unwrap();
    clear(&mut tree, whole);
    tree.set_values(sky, sized(Size::Fit, FILL)).unwrap();
    lay_out(&mut tree);
    assert_eq!(place(&tree, sky)[1], 20);
    tree.set_values(page, sized(FILL, FILL)).unwrap();
    clear(&mut tree, whole);
    // The keyboard makes less room for what is in it.
    tree.set_covered([0, 20, 0, 140]);
    lay_out(&mut tree);
    assert_eq!(place(&tree, sky), whole);
    assert_eq!(place(&tree, inside)[3], 240);
}

#[test]
fn few_changes_for_moves_and_removals() {
    let (mut tree, _, scroll) = many_rows(1000);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let count = |block: &[u8], screen: &mut Screen| {
        let before = screen.changes;
        screen.apply(block).unwrap();
        screen.changes - before
    };
    let rows = tree.kids(scroll).to_vec();
    tree.insert(scroll, 998, rows[999]).unwrap();
    assert_eq!(
        count(&tree.present(ruler).unwrap(), &mut screen),
        3,
        "one put and two places"
    );
    tree.remove(rows[999]).unwrap();
    // The last one moves up, and the scroll gets shorter.
    assert_eq!(count(&tree.present(ruler).unwrap(), &mut screen), 3);
    // One that is moved out of what is removed stays the same node.
    tree.insert(scroll, 0, rows[998]).unwrap();
    let title = tree.kids(rows[998])[0];
    tree.insert(rows[0], 0, title).unwrap();
    tree.remove(rows[998]).unwrap();
    let block = tree.present(ruler).unwrap();
    screen.apply(&block).unwrap();
    assert_eq!(screen.nodes[&title].parent, Some(rows[0]));
    assert!(!screen.nodes.contains_key(&rows[998]));
    check_screen(&tree, &screen);
}

#[test]
fn typing_is_not_sent_back() {
    let mut tree = window(300, 300);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let input = |run, value: &str| {
        Content::Input(Input {
            run,
            value: value.into(),
            hint: "Name".into(),
            lines: 1,
            ..Input::default()
        })
    };
    let field = put_leaf(&mut tree, WINDOW, input(0, ""), Values::default());
    tree.present(ruler).unwrap();
    tree.typed(field, 1, "ab").unwrap();
    tree.set_content(field, input(1, "ab")).unwrap();
    assert!(tree.present(ruler).unwrap().is_empty());
    tree.set_content(field, input(1, "AB")).unwrap();
    let mut screen = Screen::new();
    screen
        .apply(&[
            1,
            change::MAKE,
            field as u8,
            0,
            0,
            0,
            5,
            change::PUT,
            0,
            0,
            0,
            0,
            field as u8,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ])
        .unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&field].content, Some(input(1, "AB")));
}

#[test]
fn deep_trees_and_wrong_places_are_refused() {
    // A quarter of what a thread gets when nobody says how much, and here without the compiler's improvements.
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(deep_and_wrong)
        .unwrap()
        .join()
        .unwrap();
}

fn deep_and_wrong() {
    let mut tree = window(300, 300);
    let mut at = WINDOW;
    for _ in 1..MAX_DEPTH {
        at = put(&mut tree, at, Kind::Box, padded(1.0, 0.0));
    }
    let one = tree.add(Kind::Box);
    assert_eq!(tree.insert(at, 0, one), Err(Refused::TooDeep));
    // Also from the bottom up, and before it is on the screen.
    let mut top = tree.add(Kind::Row);
    for _ in 1..MAX_DEPTH {
        let around = tree.add(Kind::Column);
        tree.insert(around, 0, top).unwrap();
        top = around;
    }
    let around = tree.add(Kind::Column);
    assert_eq!(tree.insert(around, 0, top), Err(Refused::TooDeep));
    assert_eq!(tree.insert(WINDOW, 0, top), Err(Refused::TooDeep));
    let mut screen = Screen::new();
    screen
        .apply(&tree.present(&mut |_: &[u8]| Vec::new()).unwrap())
        .unwrap();
    check_screen(&tree, &screen);

    let text = put_text(&mut tree, WINDOW, "a");
    assert_eq!(tree.insert(text, 0, one), Err(Refused::HoldsNothing));
    assert_eq!(tree.insert(one, 0, one), Err(Refused::InsideItself));
    assert_eq!(tree.insert(one, 0, WINDOW), Err(Refused::InsideItself));
    assert_eq!(tree.insert(one, 0, 99_999), Err(Refused::NoNode));
    assert_eq!(
        tree.set_content(text, Content::Canvas(Vec::new())),
        Err(Refused::OtherPart)
    );
    tree.remove(text).unwrap();
    assert_eq!(tree.remove(text), Err(Refused::NoNode));
}

#[test]
fn a_part_hears_only_what_it_can() {
    let mut tree = window(300, 300);
    let card = put(&mut tree, WINDOW, Kind::Box, padded(1.0, 0.0));
    let list = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        padded(1.0, 0.0),
    );
    let text = put_text(&mut tree, WINDOW, "a");
    assert_eq!(tree.set_hears(card, 15), Ok(()));
    assert_eq!(tree.set_hears(card, 16), Err(Refused::OtherPart));
    assert_eq!(tree.set_hears(list, 16), Ok(()));
    assert_eq!(tree.set_hears(list, 1), Err(Refused::OtherPart));
    assert_eq!(tree.set_hears(text, 1), Err(Refused::OtherPart));
    assert_eq!(tree.set_hears(text, 0), Ok(()));
    // A native view that holds others is a box to all but the renderer.
    let holder = tree.add_holder();
    tree.insert(WINDOW, 0, holder).unwrap();
    assert_eq!(tree.insert(holder, 0, text), Ok(()));
    assert_eq!(tree.set_hears(holder, 15), Ok(()));
    assert_eq!(tree.set_look(holder, None), Ok(()));
    assert_eq!(tree.set_kind(holder, Kind::Row), Err(Refused::OtherPart));
    assert_eq!(tree.part(slot(holder)), 8);
}

#[test]
fn numbers_that_make_no_sense_do_no_harm() {
    let odd = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -5.0,
        0.0,
        1e30,
        1e-30,
    ];
    let mut rng = Rng(5);
    for round in 0..500 {
        let mut tree = Tree::new();
        tree.set_window(
            300,
            300,
            rng.pick(&[1.0, 2.625, f32::NAN, 0.0]),
            round % 2 == 0,
        );
        let mut holders = vec![WINDOW];
        for _ in 0..12 {
            let place = rng.pick(&[0, 7, 65_534, 65_535, u32::MAX]);
            let mut one = || rng.pick(&odd);
            let values = Values {
                pad: [[one(), one()], [one(), one()]],
                gap: one(),
                size: [Size::Fill(one()), Size::Part(one())],
                smallest: [one(), one()],
                largest: [one(), one()],
                ..Values::default()
            };
            let look = Look {
                fill: Color::Named(place),
                angle: one(),
                corners: [one(), one(), one(), one()],
                border: one(),
                shadow: one(),
                shadow_down: one(),
                opacity: one(),
                scale: one(),
                blur: one(),
                ..Look::default()
            };
            let style = Style {
                size: one(),
                line_height: one(),
                spacing: one(),
                ..Style::default()
            };
            let motion = Motion::Time {
                ms: one(),
                curve: [one(), one(), one(), one()],
            };
            let spring = Motion::Spring {
                stiffness: one(),
                damping: one(),
            };
            tree.set_motions(vec![motion, spring]);
            let number = rng.below(9) as u16;
            let parent = rng.pick(&holders);
            let grid = Kind::Grid(Columns::Smallest(rng.pick(&odd)));
            let kind = rng.pick(&[Kind::Row, Kind::Column, DOWN, grid]);
            let holder = put(&mut tree, parent, kind, values);
            holders.push(holder);
            tree.set_motion(holder, number).unwrap();
            let _ = tree.set_look(holder, Some(look));
            let text = Paragraph {
                style: style.clone(),
                pieces: vec![Piece {
                    text: "some words".into(),
                    style: Style {
                        weight: number * 400,
                        lines: number as u8,
                        behind: Color::Named(place),
                        ..style
                    },
                    link: number,
                    picture: None,
                }],
                ..Paragraph::default()
            };
            put_leaf(&mut tree, parent, Content::Text(text), Values::default());
        }
        let mut screen = Screen::new();
        screen
            .apply(
                &tree
                    .present(&mut |block: &[u8]| Ruler::default().measure(block))
                    .unwrap(),
            )
            .unwrap();
    }
}

fn random_size(rng: &mut Rng) -> Size {
    match rng.below(12) {
        0..5 => Size::Fit,
        5..7 => Size::Fill(rng.pick(&[1.0, 2.0, 0.3])),
        7..9 => Size::Fixed(rng.below(900) as f32 / 7.0),
        9..11 => Size::Part(rng.pick(&[0.5, 0.33, 1.0])),
        _ => Size::Least,
    }
}

fn random_values(rng: &mut Rng) -> Values {
    let mut values = Values {
        size: [random_size(rng), random_size(rng)],
        ..Values::default()
    };
    if rng.percent(40) {
        values.pad = [
            [rng.below(20) as f32 / 3.0, 4.0],
            [rng.below(9) as f32, 0.0],
        ];
        values.gap = rng.below(30) as f32 / 4.0;
    }
    if rng.percent(15) {
        values.smallest = [rng.below(90) as f32, 0.0];
        values.largest = [120.5, rng.below(200) as f32];
    }
    values.align = rng.pick(&[
        None,
        None,
        Some(Align::Start),
        Some(Align::Centre),
        Some(Align::End),
        Some(Align::Baseline),
    ]);
    values.justify = rng.pick(&[
        Justify::Start,
        Justify::Centre,
        Justify::End,
        Justify::Between,
    ]);
    values
}

fn random_text(rng: &mut Rng) -> Content {
    let count = 1 + rng.below(8);
    let text: Vec<&str> = (0..count)
        .map(|_| rng.pick(&["a", "word", "lengthy", "an", "extraordinary"]))
        .collect();
    let mut content = words(&text.join(" "));
    if let Content::Text(paragraph) = &mut content
        && rng.percent(20)
    {
        paragraph.pieces.push(Piece {
            text: " more".into(),
            style: Style {
                behind: Color::Named(rng.below(3) as u32),
                ..Style::default()
            },
            link: rng.below(3) as u16,
            picture: None,
        });
    }
    content
}

fn random_content(rng: &mut Rng) -> Content {
    match rng.below(8) {
        0 => Content::Image {
            source: "a".into(),
            fit: Fit::Fit,
            tint: Color::Is(rng.below(3) as u32),
            corners: std::array::from_fn(|_| (rng.below(5) * 4) as f32),
        },
        1 => Content::Input(Input {
            run: rng.below(9) as u32,
            value: "typed words".into(),
            hint: "hint".into(),
            lines: rng.below(3) as u16,
            purpose: rng.pick(&[Purpose::Any, Purpose::Code]),
            bits: rng.below(8) as u8,
            most: rng.below(9) as u16,
            enter: rng.pick(&[Enter::Auto, Enter::Send]),
            ..Input::default()
        }),
        2 => random_phone(rng),
        _ => random_text(rng),
    }
}

fn random_phone(rng: &mut Rng) -> Content {
    Content::Phone {
        name: "map".into(),
        data: vec![1; rng.below(3)],
    }
}

fn random_kind(rng: &mut Rng) -> Kind {
    let columns = rng.pick(&[
        Columns::Count(3),
        Columns::Count(1),
        Columns::Smallest(40.0),
    ]);
    let scroll = Kind::Scroll {
        across: rng.percent(50),
    };
    rng.pick(&[
        Kind::Row,
        Kind::Row,
        Kind::Column,
        Kind::Column,
        Kind::Box,
        Kind::Stack,
        Kind::Grid(columns),
        Kind::Own,
        Kind::Own,
        scroll,
    ])
}

fn random_change(tree: &mut Tree, rng: &mut Rng, known: &mut Vec<Id>) {
    let holds = |tree: &Tree, id: Id| {
        tree.nodes[slot(id)]
            .kind
            .is_some_and(|kind| kind != Kind::Space)
    };
    let id = rng.pick(known);
    match rng.below(20) {
        0..7 => {
            let new = match rng.below(9) {
                0..4 => tree.add(random_kind(rng)),
                4 => tree.add(Kind::Space),
                5 => {
                    let new = tree.add_holder();
                    tree.set_content(new, random_phone(rng)).unwrap();
                    new
                }
                _ => tree.add_leaf(random_content(rng)),
            };
            tree.set_values(new, random_values(rng)).unwrap();
            if tree.nodes[slot(new)].own.is_none() {
                let _ = tree.set_own_size(new, [rng.below(200) as i32, rng.below(200) as i32]);
            }
            if holds(tree, id) {
                tree.insert(id, rng.below(6), new).unwrap();
            }
            known.push(new);
        }
        7..9 => {
            // Moves can fail, and can take something off the screen by putting it into a node that isn't on it.
            let to = rng.pick(known);
            let _ = tree.insert(to, rng.below(6), id);
        }
        9 => {
            if known.len() > 30 || rng.percent(30) {
                let _ = tree.remove(id);
                known.retain(|&id| tree.known(id).is_ok());
            }
        }
        10..13 => tree.set_values(id, random_values(rng)).unwrap(),
        13..15 => {
            let _ = tree.set_content(id, random_content(rng));
        }
        15 if rng.percent(10) => {
            tree.set_covered([0, rng.below(20) as i32, 0, rng.below(40) as i32])
        }
        15 => {
            let look = Look {
                angle: rng.below(3) as f32,
                fill: Color::Named(rng.below(3) as u32),
                ..Look::default()
            };
            let _ = tree.set_look(id, rng.percent(60).then_some(look));
        }
        16 => {
            let _ = tree.set_hears(id, [0, 1, 2, 4, 40, 16, 64][rng.below(7)]);
            let says = Says {
                state: rng.below(3) as u8,
                ..Says::default()
            };
            let _ = tree.set_says(id, rng.percent(50).then_some(says));
            let _ = tree.set_zoom(id, rng.pick(&[1.0, 1.0, 4.0, f32::NAN]));
            let offers = (0..rng.below(3)).map(|it| format!("offer {it}"));
            let _ = tree.set_offers(id, offers.collect());
            let _ = tree.set_tip(id, rng.pick(&["", "", "what it is"]));
            let _ = tree.set_carries(id, rng.pick(&["", "", "drag me"]));
        }
        17 => {
            let _ = tree.set_kind(id, random_kind(rng));
        }
        18 if rng.percent(60) => {
            let to = rng.pick(known);
            let number = |rng: &mut Rng| rng.below(300) as f32 - 100.0;
            let follow = Follow {
                what: rng.pick(&[Changes::Opacity, Changes::Across, Changes::Turn]),
                along: rng.pick(&[
                    Along::Time(3),
                    Along::FingerAcross(to),
                    Along::Scroll(to),
                    Along::Slip(to),
                ]),
                again: rng.percent(20),
                points: (0..rng.below(4))
                    .map(|_| [number(rng), number(rng)])
                    .collect(),
            };
            let some = rng.percent(80);
            let _ = tree.set_follows(id, if some { vec![follow] } else { vec![] });
            let _ = tree.set_slip(
                to,
                rng.pick(&[0.0, 74.0, 110.0]),
                rng.percent(50),
                rng.percent(50),
                rng.percent(50),
            );
            if rng.percent(20) {
                tree.show_slip(to);
            }
            let places = if rng.percent(50) {
                Places::Children
            } else {
                Places::At((0..rng.below(4)).map(|_| number(rng)).collect())
            };
            let at = rng.below(4);
            let _ = tree.set_places(
                to,
                rng.percent(80).then_some(Rest {
                    places,
                    at,
                    tick: false,
                    settle: 0,
                }),
            );
        }
        18 => {
            let _ = tree.set_own_size(id, [rng.below(300) as i32, rng.below(300) as i32]);
        }
        _ => {
            if rng.percent(30) {
                tree.set_window(
                    200 + rng.below(3) as i32 * 77,
                    400,
                    rng.pick(&[1.0, 1.0, 2.625]),
                    rng.percent(30),
                );
            }
            tree.set_colors(
                (0..3 + rng.below(3))
                    .map(|_| rng.below(9) as u32)
                    .collect::<Vec<_>>(),
            );
            tree.set_motions(vec![Motion::Spring {
                stiffness: 1.0 + rng.below(5) as f32,
                damping: 1.0,
            }]);
            tree.set_motion(id, rng.below(3) as u16).unwrap();
        }
    }
}

/// The same tree, made from the start. Gives the node there for each one here.
fn copy(tree: &Tree) -> (Tree, Vec<(Id, Id)>) {
    let mut new = Tree::new();
    new.set_window(
        tree.window[X],
        tree.window[Y],
        tree.unit,
        tree.right_to_left,
    );
    new.set_covered(tree.covered);
    new.set_values(WINDOW, tree.nodes[0].values).unwrap();
    new.set_look(WINDOW, tree.paint[0].look.now.as_deref().cloned())
        .unwrap();
    new.set_hears(WINDOW, tree.paint[0].hears.now).unwrap();
    new.set_colors(tree.colors.now.clone());
    new.set_motions(tree.motions.now.clone());
    let mut pairs = vec![(WINDOW, WINDOW)];
    let mut next = 0;
    while next < pairs.len() {
        let (old_parent, new_parent) = pairs[next];
        next += 1;
        for &kid in tree.kids(old_parent) {
            let (node, paint) = (&tree.nodes[slot(kid)], &tree.paint[slot(kid)]);
            let id = match (node.kind, &paint.content.now) {
                (Some(kind), None) => new.add(kind),
                (Some(kind), Some(content)) => {
                    let id = new.add_holder();
                    assert_eq!(kind, Kind::Box);
                    new.set_content(id, content.clone()).unwrap();
                    id
                }
                (None, content) => new.add_leaf(content.clone().unwrap()),
            };
            new.set_values(id, node.values).unwrap();
            if let (Some(own), false) = (node.own, tree.is_text(slot(kid))) {
                new.set_own_size(id, own).unwrap();
            }
            if node.kind.is_some() {
                let _ = new.set_look(id, paint.look.now.as_deref().cloned());
                let _ = new.set_offers(id, paint.offers.now.clone());
                let _ = new.set_tip(id, &paint.tip.now);
                let _ = new.set_carries(id, &paint.carries.now);
                let _ = new.set_zoom(id, paint.zoom.now[0]);
            } else if tree.can_fade(slot(kid)) {
                let _ = new.set_look(id, paint.look.now.as_deref().cloned());
            }
            new.set_hears(id, paint.hears.now).unwrap();
            new.set_says(id, paint.says.now.as_deref().cloned())
                .unwrap();
            new.insert(new_parent, usize::MAX, id).unwrap();
            pairs.push((kid, id));
        }
    }
    (new, pairs)
}

/// Everything a user can notice, without numbers of nodes. A box that draws, hears and says nothing is left out, because a
/// renderer that once needed one keeps it. What is in such a box counts from the one around it.
fn noticed(screen: &Screen) -> String {
    fn add(screen: &Screen, id: Id, from: [i32; 2], depth: usize, out: &mut String) {
        for &kid in &screen.nodes[&id].kids {
            let mut node = screen.nodes[&kid].clone();
            node.place[0] += from[0];
            node.place[1] += from[1];
            let at = [node.place[0], node.place[1]];
            let plain = Look::default() == node.look && Says::default() == node.says;
            if node.part == 1
                && plain
                && node.hears == 0
                && node.offers.is_empty()
                && node.tip.is_empty()
                && node.carries.is_empty()
                && node.zoom[0] == 1.0
            {
                add(screen, kid, at, depth, out);
                continue;
            }
            // Where the user has scrolled to isn't in the tree.
            (node.kids, node.parent, node.scrolled) = (Vec::new(), None, [0; 2]);
            // Those have numbers of other nodes in them. `check_screen` looks at them.
            (node.follows, node.rest) = (Vec::new(), None);
            (node.slip, node.slipped, node.slip_first, node.slip_stay) = (0.0, false, false, false);
            *out += &format!("{:1$}{node:?}\n", "", depth);
            add(screen, kid, [0; 2], depth + 1, out);
        }
    }
    let window = &screen.nodes[&WINDOW];
    // Places at the end that can't be seen are there because something once used them.
    let used = screen.colors.iter().rposition(|&color| color != 0);
    let colors = &screen.colors[..used.map_or(0, |last| last + 1)];
    let mut out = format!(
        "{:?} {} {colors:?} {:?}\n",
        window.look, window.hears, screen.motions
    );
    add(screen, WINDOW, [0; 2], 0, &mut out);
    out
}

/// Whether the renderer has exactly what the tree says.
fn check_screen(tree: &Tree, screen: &Screen) {
    let mut left = vec![WINDOW];
    let mut found = 0;
    while let Some(host) = left.pop() {
        found += 1;
        let mut kids = Vec::new();
        tree.gather(slot(host), &mut kids);
        assert_eq!(screen.nodes[&host].kids, kids);
        for &kid in &kids {
            let (node, paint, shown) = (
                &tree.nodes[slot(kid)],
                &tree.paint[slot(kid)],
                &screen.nodes[&kid],
            );
            // Added up here in another way than in `write`.
            let [mut x, mut y] = node.at;
            let mut up = node.parent;
            while up != host {
                x += tree.nodes[slot(up)].at[X];
                y += tree.nodes[slot(up)].at[Y];
                up = tree.nodes[slot(up)].parent;
            }
            let mut place = [x, y, node.size[X], node.size[Y]];
            if node.kind.is_none() {
                let ([start, end], [top, bottom]) =
                    (tree.pads(slot(kid), X), tree.pads(slot(kid), Y));
                place[0] += if tree.right_to_left { end } else { start } as i32;
                place[1] += top as i32;
                place[2] = (place[2] - (start + end) as i32).max(0);
                place[3] = (place[3] - (top + bottom) as i32).max(0);
            }
            assert_eq!(shown.place, place);
            assert_eq!(shown.part, tree.part(slot(kid)));
            assert_eq!(shown.content, paint.content.now);
            assert_eq!(
                shown.look,
                paint.look.now.as_deref().cloned().unwrap_or_default()
            );
            assert_eq!(shown.hears, paint.hears.now);
            assert_eq!(shown.carries, paint.carries.now);
            assert_eq!(shown.follows, tree.follows(slot(kid)));
            let places: Vec<f32> = tree.places(slot(kid)).iter().map(|it| it.0).collect();
            let rests = shown.rest.as_ref().map_or(&[][..], |it| &it.0);
            assert_eq!(rests, places);
            let slip = paint.moves.as_ref().map(|it| it.slip).unwrap_or_default();
            assert_eq!((shown.slip, shown.slipped), (slip.height, slip.away));
            assert_eq!((shown.slip_first, shown.slip_stay), (slip.first, slip.stay));
            assert_eq!(
                shown.says,
                paint.says.now.as_deref().cloned().unwrap_or_default()
            );
            if let Some(Kind::Scroll { across }) = node.kind {
                assert_eq!(
                    shown.scroll,
                    Some((across, paint.clip_cross, paint.bars, node.inside))
                );
            }
        }
        left.extend(kids);
    }
    assert_eq!(found, screen.nodes.len());
}

#[test]
fn a_changed_tree_is_laid_out_like_a_new_one() {
    let mut most = 0;
    for seed in 0..400 {
        let mut rng = Rng(seed);
        let mut tree = window(300, 400);
        let mut screen = Screen::new();
        let mut known = vec![WINDOW];
        let mut dropped: Vec<Id> = Vec::new();
        for round in 0..40 {
            let before: Vec<Id> = screen.nodes.keys().copied().collect();
            for _ in 0..1 + rng.below(if round == 0 { 110 } else { 5 }) {
                random_change(&mut tree, &mut rng, &mut known);
            }
            let mut ruler = Ruler::default();
            if rng.percent(5) {
                // One that fails in between changes nothing about what comes out later.
                let _ = tree.layout(&mut Broken);
            }
            if rng.percent(20) {
                tree.layout(&mut ruler).unwrap();
                random_change(&mut tree, &mut rng, &mut known);
                ruler.calls = 0;
            }
            if rng.percent(10) {
                tree.begin_again();
                screen = Screen::new();
            }
            let block = tree.present(&mut ruler).unwrap();
            assert!(ruler.calls <= 2);
            screen
                .apply(&block)
                .unwrap_or_else(|mistake| panic!("seed {seed}, round {round}: {mistake:?}"));
            check_screen(&tree, &screen);
            dropped.extend(before.iter().filter(|&&id| tree.known(id).is_err()));
            for id in &dropped {
                assert!(!screen.nodes.contains_key(id), "a number came back");
                let tap = tap(*id);
                assert_eq!(tree.deliver(&tap), Ok(None));
            }
            let (mut new, pairs) = copy(&tree);
            let mut fresh = Screen::new();
            fresh
                .apply(&new.present(&mut Ruler::default()).unwrap())
                .unwrap();
            assert_eq!(
                noticed(&screen),
                noticed(&fresh),
                "seed {seed}, round {round}"
            );
            most = most.max(pairs.len());
            for (old, same) in pairs {
                let (a, b) = (&tree.nodes[slot(old)], &new.nodes[slot(same)]);
                assert_eq!(
                    (a.at, a.size, a.inside),
                    (b.at, b.size, b.inside),
                    "seed {seed}, round {round}, node {old}"
                );
            }
            assert!(
                tree.present(&mut |_: &[u8]| unreachable!())
                    .unwrap()
                    .is_empty()
            );
        }
    }
    assert!(most > 40, "the trees were small: {most}");
}

const QUICK: Motion = Motion::Time {
    ms: 200.0,
    curve: [0.0, 0.0, 1.0, 1.0],
};

/// Whatever else changes meanwhile, nothing is left over once all motions have ended.
#[test]
fn parts_that_go_leave_nothing_behind() {
    let mut leaving = 0;
    for seed in 0..400 {
        let mut rng = Rng(seed);
        let (mut tree, mut screen) = (window(300, 400), Screen::new());
        let (mut known, mut now) = (vec![WINDOW], 0);
        for round in 0..40 {
            for _ in 0..1 + rng.below(if round == 0 { 90 } else { 5 }) {
                let way = |rng: &mut Rng| rng.pick(&[Way::None, Way::Fade, Way::Grow, Way::Slide]);
                let ways = Ways {
                    enter: way(&mut rng),
                    exit: way(&mut rng),
                    motion: rng.below(3) as u16,
                };
                let id = rng.pick(&known);
                tree.set_ways(id, ways).unwrap();
                let _ = tree.comes(id);
                let id = rng.pick(&known);
                if rng.percent(20) && id != WINDOW {
                    tree.goes(id).unwrap();
                    let _ = tree.remove(id);
                    known.retain(|&id| tree.known(id).is_ok());
                }
                random_change(&mut tree, &mut rng, &mut known);
                tree.set_motions(vec![QUICK]);
            }
            if rng.percent(5) {
                tree.begin_again();
                screen = Screen::new();
                assert_eq!(tree.next_end(), None);
            }
            let ends = rng.percent(30);
            now += if ends { 200 } else { rng.below(90) as i64 };
            tree.set_now(now);
            let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
            let block = tree.present(ruler).unwrap();
            screen
                .apply(&block)
                .unwrap_or_else(|mistake| panic!("seed {seed}, round {round}: {mistake:?}"));
            leaving += tree.leaving.len();
            if ends {
                now += 200;
                tree.set_now(now);
                let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
                screen.apply(&tree.present(ruler).unwrap()).unwrap();
                assert_eq!(tree.next_end(), None);
                check_screen(&tree, &screen);
            }
        }
    }
    assert!(leaving > 1000, "only {leaving} had a way out");
}

#[test]
fn a_part_comes_and_goes_as_its_ways_say() {
    let mut tree = window(100, 200);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    tree.set_motions(vec![QUICK]);
    let fixed = Values {
        size: [Size::Fixed(50.0), Size::Fixed(20.0)],
        ..Values::default()
    };
    let card = put(&mut tree, WINDOW, Kind::Box, fixed);
    let ways = |enter, exit| Ways {
        enter,
        exit,
        motion: 1,
    };
    tree.set_ways(card, ways(Way::Fade, Way::Slide)).unwrap();
    tree.set_hears(card, hears::TAP).unwrap();
    tree.comes(card).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    // It's there at the end, on the way from where it can't be seen.
    assert_eq!(screen.nodes[&card].look.opacity, 1.0);
    // The table, make, put, place and hears of a usual one, and then two looks for the way.
    assert_eq!(screen.changes, 7);

    tree.goes(card).unwrap();
    tree.remove(card).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let gone = &screen.nodes[&card];
    assert_eq!((gone.place, gone.hears), ([0, 20, 50, 20], 0));
    assert_eq!(tree.next_end(), Some(200));
    tree.set_now(199);
    assert!(tree.present(ruler).unwrap().is_empty());
    tree.set_now(200);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes.contains_key(&card));
    assert_eq!(tree.next_end(), None);

    // One that only goes out of sight does so at once.
    let row = put(&mut tree, WINDOW, Kind::Box, fixed);
    tree.set_ways(row, ways(Way::Slide, Way::Slide)).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    tree.remove(row).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes.len(), 1);

    // A clock that was turned back holds nothing up.
    let last = put(&mut tree, WINDOW, Kind::Box, fixed);
    tree.set_ways(last, ways(Way::None, Way::Grow)).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    tree.goes(last).unwrap();
    tree.remove(last).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&last].look.opacity, 0.0);
    tree.set_now(-1_000_000);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes.len(), 1);
}

#[test]
fn a_spring_exit_ends_at_rest() {
    use super::ways::spring_ms;

    // Underdamped (ratio 0.8), critically damped (1.0), overdamped (2.0), and very slow (capped at 10s).
    let k = 300.0f32;
    let under = 2.0 * 0.8 * k.sqrt();
    let crit = 2.0 * 1.0 * k.sqrt();
    let over = 2.0 * 2.0 * k.sqrt();
    assert_eq!(spring_ms(k, under), 506);
    assert_eq!(spring_ms(k, crit), 405);
    assert_eq!(spring_ms(k, over), 1509);
    assert_eq!(spring_ms(0.01, 0.01), 10_000);

    let mut tree = window(100, 200);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    let motion = tree.motion_for(Motion::Spring {
        stiffness: k,
        damping: under,
    });
    let fixed = Values {
        size: [Size::Fixed(50.0), Size::Fixed(20.0)],
        ..Values::default()
    };
    let card = put(&mut tree, WINDOW, Kind::Box, fixed);
    tree.set_ways(
        card,
        Ways {
            enter: Way::Fade,
            exit: Way::Grow,
            motion,
        },
    )
    .unwrap();
    tree.comes(card).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.motions.len(), 1);

    tree.goes(card).unwrap();
    tree.remove(card).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(screen.nodes.contains_key(&card));
    assert_eq!(tree.next_end(), Some(506));

    tree.set_now(505);
    assert!(tree.present(ruler).unwrap().is_empty());
    assert!(screen.nodes.contains_key(&card));

    tree.set_now(506);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes.contains_key(&card));
    assert_eq!(tree.next_end(), None);
}

#[test]
fn a_row_can_stand_on_one_line_of_writing() {
    // Letters of this size are as tall, and three quarters of that are above the line.
    let ruler = &mut |block: &[u8]| {
        let size = |(_, text): &(i32, Paragraph)| {
            let size = text.pieces[0].style.size as i32;
            [size * 3, size, size * 3 / 4, 1]
        };
        write_answers(
            &read_questions(block)
                .unwrap()
                .iter()
                .map(size)
                .collect::<Vec<_>>(),
        )
    };
    let sized_text = |size: f32| {
        let mut content = words("abc");
        if let Content::Text(paragraph) = &mut content {
            paragraph.pieces[0].style.size = size;
        }
        content
    };
    let mut tree = window(500, 500);
    let row = Values {
        align: Some(Align::Baseline),
        ..Values::default()
    };
    let row = put(&mut tree, WINDOW, Kind::Row, row);
    let large = put_leaf(&mut tree, row, sized_text(40.0), Values::default());
    let small = put_leaf(&mut tree, row, sized_text(16.0), Values::default());
    // As in a button, and in a card where it isn't the first line of a row but of a column.
    let button = put(&mut tree, row, Kind::Box, padded(10.0, 0.0));
    let label = put_leaf(&mut tree, button, sized_text(20.0), Values::default());
    let tall = Values {
        justify: Justify::Centre,
        ..sized(Size::Fit, Size::Fixed(48.0))
    };
    let column = put(&mut tree, row, Kind::Column, tall);
    let inside = put_leaf(&mut tree, column, sized_text(8.0), Values::default());
    let shape = Content::Canvas(Vec::new());
    let shape = put_leaf(&mut tree, row, shape, Values::default());
    tree.set_own_size(shape, [10, 10]).unwrap();
    tree.layout(ruler).unwrap();
    let top = |tree: &Tree, id: Id| tree.nodes[slot(id)].at[Y];
    // The line of the large one is the lowest.
    assert_eq!(top(&tree, large), 0);
    assert_eq!(top(&tree, small) + 12, 30);
    assert_eq!(top(&tree, button) + top(&tree, label) + 15, 30);
    assert_eq!(top(&tree, column) + top(&tree, inside) + 6, 30);
    assert_eq!(top(&tree, shape) + 10, 30);
    // As tall as what sticks out below the line: 48 - 20 - 6 of the column.
    assert_eq!(tree.size(row).unwrap()[Y], 30 + 22);

    // Rows inside each other. Asking each child more than once in each of them would take years.
    let values = Values {
        align: Some(Align::Baseline),
        ..Values::default()
    };
    let mut row = WINDOW;
    let mut all = Vec::new();
    for _ in 0..60 {
        row = put(&mut tree, row, Kind::Row, values);
        all.push(put_leaf(
            &mut tree,
            row,
            sized_text(16.0),
            Values::default(),
        ));
    }
    let deepest = put_leaf(&mut tree, row, sized_text(40.0), Values::default());
    tree.layout(ruler).unwrap();
    let place = |id: Id| {
        let (mut at, mut y) = (id, 0);
        while at != WINDOW {
            y += tree.nodes[slot(at)].at[Y];
            at = tree.nodes[slot(at)].parent;
        }
        y
    };
    let line = place(deepest) + 30;
    assert!(all.iter().all(|&id| place(id) + 12 == line));
}

/// A list in a window, and what the renderer shows of it.
struct Rows {
    tree: Tree,
    list: List,
    scroll: Id,
    screen: Screen,
    /// The number of each row and its real length.
    real: Vec<(usize, i32)>,
}

const GAP: i32 = 7;

impl Rows {
    fn new(real: Vec<(usize, i32)>, across: bool, right_to_left: bool) -> Self {
        let mut tree = Tree::new();
        tree.set_window(if across { 500 } else { 300 }, 500, 1.0, right_to_left);
        let scroll = put(
            &mut tree,
            WINDOW,
            Kind::Scroll { across },
            Values {
                size: [FILL; 2],
                ..padded(9.0, GAP as f32)
            },
        );
        let list = List::new(&tree, scroll, real.len(), 100).unwrap();
        Rows {
            tree,
            list,
            scroll,
            screen: Screen::new(),
            real,
        }
    }

    fn update(&mut self) {
        let (real, axis) = (&self.real, self.list.axis);
        let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
        let make = &mut |tree: &mut Tree, row: usize, id: Id| {
            let mut values = Values::default();
            values.size[axis] = Size::Fixed(real[row].1 as f32);
            let name = real[row].0.to_string();
            put_leaf(
                tree,
                id,
                Content::Phone {
                    name,
                    data: Vec::new(),
                },
                values,
            );
        };
        self.list.update(&mut self.tree, make, ruler).unwrap();
        self.screen
            .apply(&self.tree.present(ruler).unwrap())
            .unwrap();
        check_screen(&self.tree, &self.screen);
    }

    /// Takes some rows to another place, which counts without them. Those that are in the tree before and after are the same nodes.
    fn take_to(&mut self, rng: &mut Rng) {
        let made = self.list.made();
        let count = 1 + rng.below(4);
        let near = |rng: &mut Rng| made.start + rng.below(made.len());
        let from = if rng.percent(70) {
            near(rng)
        } else {
            rng.below(self.real.len())
        };
        let from = from.min(self.real.len() - count);
        let to = if rng.percent(70) {
            near(rng)
        } else {
            rng.below(self.real.len())
        };
        let to = to.min(self.real.len() - count);
        let lifted = (0..count).filter_map(|it| {
            let node = self.list.lift(&mut self.tree, from + it)?;
            Some((to + it, node))
        });
        let lifted: Vec<_> = lifted.collect();
        assert!(!made.contains(&from) || !lifted.is_empty());
        let moved: Vec<_> = self.real.drain(from..from + count).collect();
        self.list.remove(&mut self.tree, from..from + count);
        self.real.splice(to..to, moved);
        self.list.insert(&mut self.tree, to, count);
        self.list.put(lifted.clone());
        self.update();
        for (row, node) in lifted {
            assert!(self.list.row(row).is_none_or(|it| it == node));
        }
    }

    /// Moves the scroll as a finger does, before the engine knows of it.
    fn finger(&mut self, by: i32) {
        let axis = self.list.axis;
        let node = self.screen.nodes.get_mut(&self.scroll).unwrap();
        let furthest = node.scroll.unwrap().3[axis] - node.place[2 + axis];
        node.scrolled[axis] = (node.scrolled[axis] + by).clamp(0, furthest.max(0));
        self.list.scrolled(&self.tree, node.scrolled);
    }

    /// Each row the user sees: its number, and where it starts and ends in the window.
    fn seen(&self) -> Vec<(usize, i32, i32)> {
        let axis = self.list.axis;
        let node = &self.screen.nodes[&self.scroll];
        let rows = node.kids.iter().map(|kid| {
            let kid = &self.screen.nodes[kid];
            let Some(Content::Phone { name, .. }) = &kid.content else {
                unreachable!()
            };
            let start = kid.place[axis] - node.scrolled[axis];
            (name.parse().unwrap(), start, start + kid.place[2 + axis])
        });
        let mut rows: Vec<_> = rows
            .filter(|&(_, start, end)| end > 0 && start < node.place[2 + axis])
            .collect();
        rows.sort_by_key(|row| row.1);
        rows
    }

    /// No hole anywhere between the edges.
    fn check_full(&self) {
        let seen = self.seen();
        let ([first, .., last] | [first @ last]) = &seen[..] else {
            panic!("no row can be seen")
        };
        assert!(first.1 <= 9 && last.2 >= 500 - 9, "{seen:?}");
        assert!(
            seen.windows(2).all(|two| two[1].1 - two[0].2 == GAP),
            "{seen:?}"
        );
        // Twice as many windows in a fast one.
        let fast = self.list.speed.abs() * 3 > 500 / 2;
        assert!(self.list.made().len() < if fast { 120 } else { 60 });
        assert_eq!(self.tree.kids(self.scroll).len(), self.list.made().len());
        // The window, the scroll, and each row with what is in it. Nothing is left over.
        let nodes = self.tree.nodes.iter().filter(|it| it.alive).count();
        assert_eq!(nodes, 2 + 2 * self.list.made().len());
    }
}

fn same_places(before: &[(usize, i32, i32)], after: &[(usize, i32, i32)]) -> usize {
    let both = before
        .iter()
        .filter_map(|a| after.iter().find(|b| a.0 == b.0).map(|b| (a, b)));
    both.inspect(|(a, b)| assert_eq!(a, b, "a row jumped"))
        .count()
}

#[test]
fn a_list_never_jumps_and_never_has_a_hole() {
    for seed in 0..150 {
        let mut rng = Rng(seed);
        let (across, right_to_left) = (seed % 3 == 0, seed % 2 == 0);
        let mut next = 2000;
        let tallest = 1 + rng.below(400);
        let real = (0..next)
            .map(|i| (i, 20 + rng.below(tallest) as i32))
            .collect();
        let mut rows = Rows::new(real, across, right_to_left);
        rows.update();
        rows.check_full();
        let start = if across && right_to_left {
            rows.seen().last().unwrap().0
        } else {
            rows.seen()[0].0
        };
        assert_eq!(start, 0);
        for _ in 0..60 {
            match rng.below(11) {
                // A long jump lands where most rows above are guesses.
                0 => rows.finger(rng.below(100_000) as i32 - 50_000),
                1..8 => rows.finger(rng.below(600) as i32 - 350),
                8 => {
                    let (at, count) = (rng.below(rows.real.len()), 1 + rng.below(5));
                    let new: Vec<_> = (next..next + count)
                        .map(|i| (i, 20 + rng.below(200) as i32))
                        .collect();
                    next += count;
                    // What the user sees stays, unless the new rows go between it.
                    let made = rows.list.made();
                    let away = rows.list.at > 0 && (at < made.start || at >= made.end);
                    let before = rows.seen();
                    rows.real.splice(at..at, new);
                    rows.list.insert(&mut rows.tree, at, count);
                    rows.update();
                    rows.check_full();
                    if away {
                        assert!(same_places(&before, &rows.seen()) == before.len());
                    }
                    continue;
                }
                9 => {
                    rows.take_to(&mut rng);
                    rows.check_full();
                    continue;
                }
                _ => {
                    let at = rng.below(rows.real.len() - 5);
                    let near = rows.list.made();
                    let at = if rng.percent(50) {
                        at
                    } else {
                        near.start.min(rows.real.len() - 5)
                    };
                    let count = 1 + rng.below(4);
                    rows.real.drain(at..at + count);
                    rows.list.remove(&mut rows.tree, at..at + count);
                    rows.update();
                    rows.check_full();
                    continue;
                }
            }
            let before = rows.seen();
            rows.update();
            same_places(&before, &rows.seen());
            rows.check_full();
        }
        // All the way back, the first row is at the very start.
        for _ in 0..3000 {
            rows.finger(if across && right_to_left { 400 } else { -400 });
            let before = rows.seen();
            rows.update();
            assert!(same_places(&before, &rows.seen()) > 0);
            if rows.list.at == 0 {
                break;
            }
        }
        let seen = rows.seen();
        let (first, edge) = if across && right_to_left {
            (seen.last().unwrap(), 500 - seen.last().unwrap().2)
        } else {
            (&seen[0], seen[0].1)
        };
        assert_eq!((first.0, edge), (rows.real[0].0, 9));
    }
}

/// Which part of the old renderer's end is another one than usual.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Restart {
    Quiet,
    /// The window got higher or lower just before, and that block came when the old renderer was closed already.
    Late,
    /// The next renderer was closed too, before it showed anything.
    Twice,
    /// Not the renderer, but the scroll is another one, as when the user comes back to a page.
    Page,
}

impl Rows {
    /// Another renderer, as when Android makes the activity anew: the old one says where it is, and the new one how large its window is.
    /// `letters` changes the length of every row meanwhile, to this many hundredths.
    fn restart(&mut self, how: Restart, height: i32, letters: i32) {
        let (axis, scroll) = (self.list.axis, self.scroll);
        let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
        let size = |tree: &mut Tree, height| {
            let rtl = tree.right_to_left;
            tree.set_window(if axis == X { height } else { 300 }, height, 1.0, rtl);
        };
        let place = self.screen.nodes[&scroll].scrolled;
        let mut told = vec![4];
        told.extend(scroll.to_le_bytes());
        told.extend(place.iter().flat_map(|it| it.to_le_bytes()));
        self.tree.deliver(&told).unwrap();
        for row in &mut self.real {
            row.1 = (row.1 * letters / 100).max(1);
        }
        for row in self.list.made() {
            let leaf = self.tree.kids(self.list.row(row).unwrap())[0];
            let mut values = Values::default();
            values.size[axis] = Size::Fixed(self.real[row].1 as f32);
            self.tree.set_values(leaf, values).unwrap();
        }
        if how == Restart::Page {
            self.list.leave();
            self.tree.remove(scroll).unwrap();
            let block = self.tree.present(ruler).unwrap();
            self.screen.apply(&block).unwrap();
            size(&mut self.tree, height);
            let values = Values {
                size: [FILL; 2],
                ..padded(9.0, GAP as f32)
            };
            let kind = Kind::Scroll { across: axis == X };
            self.scroll = put(&mut self.tree, WINDOW, kind, values);
            self.list.begin_in(self.scroll);
            return self.update();
        }
        if how == Restart::Late {
            size(&mut self.tree, height);
            self.update();
        }
        self.tree.begin_again();
        self.screen = Screen::new();
        size(&mut self.tree, height);
        self.update();
        if how == Restart::Twice {
            self.tree.begin_again();
            self.screen = Screen::new();
            self.update();
        }
    }

    /// The first row that can be seen, and where it starts.
    fn top(&self) -> (usize, i32) {
        let seen = self.seen();
        if self.list.axis == X && self.tree.right_to_left {
            let last = seen.last().unwrap();
            return (last.0, self.tree.nodes[slot(self.scroll)].size[X] - last.2);
        }
        (seen[0].0, seen[0].1)
    }
}

#[test]
fn a_list_stays_where_it_is_in_another_renderer() {
    stays_after(Restart::Quiet);
}

#[test]
fn a_list_stays_where_it_is_when_the_old_renderer_missed_a_block() {
    stays_after(Restart::Late);
}

#[test]
fn a_list_stays_where_it_is_after_two_renderers() {
    stays_after(Restart::Twice);
}

#[test]
fn a_list_stays_where_it_is_when_its_page_comes_back() {
    stays_after(Restart::Page);
}

/// With the keyboard open the window is lower, and a new activity begins without it. Then rows above come into the tree that were
/// only guessed before.
fn stays_after(how: Restart) {
    for seed in 0..100 {
        let mut rng = Rng(seed);
        let (across, right_to_left) = (seed % 3 == 0, seed % 5 < 2);
        let tallest = 1 + rng.below(300);
        let real = (0..2000).map(|i| (i, 20 + rng.below(tallest) as i32));
        let mut rows = Rows::new(real.collect(), across, right_to_left);
        rows.update();
        let far = 5000 + rng.below(30_000) as i32;
        rows.finger(if across && right_to_left { -far } else { far });
        rows.update();
        for (height, letters) in [(900, 100), (500, 100), (900, 130), (500, 85), (1200, 100)] {
            let (row, start) = rows.top();
            rows.restart(how, height, letters);
            // One that is shorter now than what was scrolled away of it has nothing left to show.
            let want = if start + rows.real[row].1 > 0 {
                (row, start)
            } else {
                (row + 1, GAP)
            };
            assert_eq!(
                rows.top(),
                want,
                "{how:?} {height} {letters}, seed {seed}: {row} was at {start}"
            );
        }
    }
}

/// Checks every place that the renderer can go to with what it has, without the engine.
#[test]
fn a_header_stays_until_the_next_one_comes() {
    let mut checked = 0;
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let mut next = 600;
        let real = (0..next).map(|i| (i, 20 + rng.below(150) as i32)).collect();
        let mut rows = Rows::new(real, false, false);
        // Headers have numbers that can be divided by this one.
        let every = [2, 7, 40, 1000][seed as usize % 4];
        let stays = |rows: &mut Rows| {
            let all = rows.real.iter().enumerate();
            let stays: Vec<usize> = all
                .filter(|it| it.1.0.is_multiple_of(every))
                .map(|it| it.0)
                .collect();
            rows.list.set_stays(&stays);
        };
        stays(&mut rows);
        rows.update();
        for step in 0..40 {
            match rng.below(9) {
                0 => rows.finger(rng.below(40_000) as i32 - 20_000),
                1..6 => rows.finger(rng.below(600) as i32 - 250),
                6 => {
                    let (at, count) = (rng.below(rows.real.len()), 1 + rng.below(3));
                    let new = (next..next + count).map(|i| (i, 30 + rng.below(60) as i32));
                    let new: Vec<_> = new.collect();
                    next += count;
                    rows.real.splice(at..at, new);
                    rows.list.insert(&mut rows.tree, at, count);
                    stays(&mut rows);
                }
                7 => {
                    rows.take_to(&mut rng);
                    stays(&mut rows);
                }
                _ => {
                    let at = rng.below(rows.real.len() - 5);
                    rows.real.drain(at..at + 3);
                    rows.list.remove(&mut rows.tree, at..at + 3);
                    stays(&mut rows);
                }
            }
            rows.update();
            let node = &rows.screen.nodes[&rows.scroll];
            let own = |id: &Id| {
                let kid = &rows.screen.nodes[id];
                let Some(kid) = kid.kids.first().map(|it| &rows.screen.nodes[it]) else {
                    return kid.clone();
                };
                kid.clone()
            };
            let (at, made) = (node.scrolled[Y], rows.list.made());
            let furthest = node.scroll.unwrap().3[Y] - 500;
            let name = |shown: &Shown| match &shown.content {
                Some(Content::Phone { name, .. }) => name.parse::<usize>().unwrap(),
                _ => unreachable!(),
            };
            for scroll in (at - 200).max(0)..(at + 200).min(furthest) {
                // Where everything is seen, from the top of the window.
                let mut seen: Vec<(usize, i32, i32)> = vec![];
                for id in &node.kids {
                    let (row, inside) = (&rows.screen.nodes[id], own(id));
                    let follow = row.follows.first().map_or(0.0, |it| {
                        let [a, b] = it.points[..] else { panic!() };
                        let way = (scroll as f32).clamp(a[0], b[0]);
                        let part = if b[0] > a[0] {
                            (way - a[0]) / (b[0] - a[0])
                        } else {
                            1.0
                        };
                        a[1] + (b[1] - a[1]) * part
                    });
                    let top = row.place[Y] - scroll + follow.round() as i32;
                    seen.push((name(&inside), top, top + row.place[3]));
                }
                let is_header = |it: &&(usize, i32, i32)| it.0.is_multiple_of(every);
                let above = seen
                    .iter()
                    .filter(|it| !is_header(it) && it.1 <= 0 && it.2 > 0);
                // The header of the first row that can be seen, if that has one.
                let first = above.map(|it| it.0).next();
                let Some(first) = first else { continue };
                let place = rows.real.iter().position(|it| it.0 == first).unwrap();
                let header = rows.real[..place]
                    .iter()
                    .rposition(|it| it.0.is_multiple_of(every));
                let Some(header) = header else { continue };
                let shown = seen.iter().find(|it| it.0 == rows.real[header].0);
                let shown = shown.unwrap_or_else(|| {
                    panic!("no header {header} at {scroll} of {made:?}, seed {seed}, step {step}")
                });
                // At the top, or pushed by the next one, which is right below it then.
                let next = seen.iter().filter(is_header).find(|it| it.1 > shown.1);
                let want = next.map_or(0, |next| (next.1 - (shown.2 - shown.1)).min(0));
                assert!(
                    (shown.1 - want).abs() <= 1,
                    "{shown:?} and not {want} at {scroll}, seed {seed}, step {step}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 400_000, "only {checked}");
}

/// A slow phone shows what the engine made only when the list has moved on.
#[test]
fn a_fast_fling_has_rows_two_frames_ahead() {
    let mut rows = Rows::new((0..10_000).map(|i| (i, 60)).collect(), false, false);
    rows.update();
    for (by, times) in [(450, 8), (-450, 4)] {
        for _ in 0..times {
            rows.finger(by);
            rows.update();
        }
        let node = rows.screen.nodes.get_mut(&rows.scroll).unwrap();
        node.scrolled[Y] += 2 * by;
        rows.check_full();
        let node = rows.screen.nodes.get_mut(&rows.scroll).unwrap();
        node.scrolled[Y] -= 2 * by;
    }
    // An engine that is behind hears of three frames at once, and the page is three frames further again when its rows are shown.
    for _ in 0..3 {
        rows.finger(200);
        rows.finger(200);
        rows.finger(50);
        rows.update();
    }
    let node = rows.screen.nodes.get_mut(&rows.scroll).unwrap();
    node.scrolled[Y] += 2 * 450;
    rows.check_full();
    let node = rows.screen.nodes.get_mut(&rows.scroll).unwrap();
    node.scrolled[Y] -= 2 * 450;
    // A slow finger needs no more than half a window on each side.
    rows.finger(5);
    rows.update();
    assert!(rows.list.made().len() <= 1000 / 67 + 3);
}

#[test]
fn a_list_with_few_or_no_rows() {
    for count in [0, 1, 3] {
        let mut rows = Rows::new((0..count).map(|i| (i, 30)).collect(), false, false);
        rows.update();
        assert_eq!(rows.seen().len(), count);
        rows.list.insert(&mut rows.tree, 0, 1);
        rows.real.insert(0, (99, 40));
        rows.update();
        assert_eq!(rows.seen()[0], (99, 9, 49));
        rows.list.remove(&mut rows.tree, 0..count + 1);
        rows.real.clear();
        rows.update();
        assert!(rows.seen().is_empty());
    }
    // At the very start new rows come into sight, also when they are longer than the guess.
    let mut rows = Rows::new((0..500).map(|i| (i, 80)).collect(), false, false);
    rows.update();
    rows.list.insert(&mut rows.tree, 0, 2);
    rows.real.splice(0..0, [(900, 150), (901, 30)]);
    rows.update();
    assert_eq!(
        rows.seen()[..2],
        [(900, 9, 159), (901, 159 + GAP, 189 + GAP)]
    );
    // Rows without a height don't make all of them.
    let mut rows = Rows::new((0..100_000).map(|i| (i, 0)).collect(), false, false);
    rows.tree
        .set_values(rows.scroll, sized(FILL, FILL))
        .unwrap();
    rows.update();
    assert!(rows.list.made().len() <= 2000);
}

#[test]
fn a_row_that_grows_moves_only_what_is_below() {
    let mut rows = Rows::new((0..500).map(|i| (i, 80)).collect(), false, false);
    rows.update();
    rows.finger(3000);
    rows.update();
    let before = rows.seen();
    // One above what can be seen, and one in the middle of it.
    for (row, stays) in [(rows.list.made().start, before.len()), (before[2].0, 3)] {
        let before: Vec<_> = rows.seen();
        let kid = rows.tree.kids(rows.list.row(row).unwrap())[0];
        rows.tree
            .set_values(kid, sized(Size::Fit, Size::Fixed(123.0)))
            .unwrap();
        rows.update();
        let after = rows.seen();
        let same = before
            .iter()
            .filter(|a| after.iter().any(|b| (a.0, a.1) == (b.0, b.1)))
            .count();
        assert_eq!(same, stays);
    }
}

#[test]
fn the_bytes_of_present_are_those_of_the_docs() {
    let mut tree = window(100, 50);
    tree.set_colors(vec![0xff00_0001]);
    tree.set_motions(vec![Motion::Spring {
        stiffness: 1.0,
        damping: 2.0,
    }]);
    let card = put(&mut tree, WINDOW, Kind::Column, padded(5.0, 0.0));
    let pressed = Pressed {
        opacity: 0.5,
        scale: 1.0,
        fill: Color::Is(7),
        corners: [1.0; 4],
        shift: [0.0, 1.0],
        turn: 0.5,
    };
    tree.set_look(
        card,
        Some(Look {
            fill: Color::Named(0),
            pressed: Some(pressed),
            ..Look::default()
        }),
    )
    .unwrap();
    tree.set_hears(card, 3).unwrap();
    let text = put_text(&mut tree, card, "Hé");
    tree.set_focus(text).unwrap();
    let mut out: Vec<u8> = vec![1];
    let mut add = |parts: &[&[u8]]| parts.iter().for_each(|part| out.extend(*part));
    let (one, half) = (1f32.to_le_bytes(), 0.5f32.to_le_bytes());
    let int = i32::to_le_bytes;
    add(&[
        &[14, 1, 0],
        &[1, 0, 0, 0xff],
        &[15, 1, 0, 2],
        &one,
        &2f32.to_le_bytes(),
    ]);
    // make 1 as a box, put it into 0 at 0, place, look
    add(&[
        &[1, 1, 0, 0, 0, 1],
        &[2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
    ]);
    add(&[
        &[4, 1, 0, 0, 0],
        &int(0),
        &int(0),
        &int(100),
        &int(30),
        &[0, 0],
    ]);
    add(&[
        &[5, 1, 0, 0, 0],
        &[2, 0, 0, 0, 0],
        &[0; 5],
        &[0; 4],
        &[0; 16],
        &[0; 13],
        &[0; 13],
    ]);
    add(&[
        &one,
        &one,
        // Moved by nothing and not turned, and no blur.
        &[0; 12],
        &[0; 4],
        &[0],
        &[0; 8],
        &[1],
        &half,
        &one,
        &[1, 7, 0, 0, 0],
        // Its corners, how far it moved, and how it's turned.
        &[one; 4].concat(),
        &[0; 4],
        &one,
        &half,
        &[0, 0],
    ]);
    add(&[&[12, 1, 0, 0, 0, 3, 0]]);
    // make 2 as a text, put it into 1, place, text: a style, align, lines, one piece
    let size = 16f32.to_le_bytes();
    let style = [&[0; 4][..], &size, &[0x90, 1], &[0; 1 + 4 + 4 + 5 + 5 + 1]].concat();
    add(&[
        &[1, 2, 0, 0, 0, 2],
        &[2, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
    ]);
    add(&[
        &[4, 2, 0, 0, 0],
        &int(5),
        &int(5),
        &int(90),
        &int(20),
        &[0, 0],
    ]);
    add(&[
        &[6, 2, 0, 0, 0],
        &style,
        &[0],
        &[0, 0],
        &[0],
        &[1, 0],
        &[0],
        &[3, 0, 0, 0],
        "Hé".as_bytes(),
        &style,
        &[0, 0],
    ]);
    add(&[&[16, 2, 0, 0, 0]]);
    assert_eq!(
        tree.present(&mut |block: &[u8]| Ruler::default().measure(block))
            .unwrap(),
        out
    );
}

fn events() -> Vec<(Vec<u8>, Event)> {
    let (one, half) = (1f32.to_le_bytes(), 0.5f32.to_le_bytes());
    let five = [5, 0, 0, 0];
    let minus = (-2i32).to_le_bytes();
    let window = Window {
        width: 5,
        height: 5,
        unit: 0.5,
        font_scale: 1.0,
        free_edges: [0, 5, 0, 5],
        keyboard: 5,
        dark: true,
        less_motion: false,
        right_to_left: true,
        short_side: 5,
    };
    vec![
        (
            [&[1][..], &five, &one, &half].concat(),
            Event::Tap {
                node: 5,
                at: [1.0, 0.5],
            },
        ),
        (
            vec![14, 1, 0],
            Event::Backs {
                on: true,
                from_right: false,
            },
        ),
        ([&[15][..], &five].concat(), Event::Arrives(5)),
        (
            [&[16][..], &five, &one].concat(),
            Event::Zoomed {
                node: 5,
                scale: 1.0,
            },
        ),
        ([&[2][..], &five].concat(), Event::Long(5)),
        (
            [&[3][..], &five, &[1], &one, &half, &half, &one, &one, &half].concat(),
            Event::Drag {
                node: 5,
                state: DragState::Moves,
                by: [1.0, 0.5],
                speed: [0.5, 1.0],
                from: [1.0, 0.5],
            },
        ),
        (
            [&[4][..], &five, &minus, &five].concat(),
            Event::Scrolled {
                node: 5,
                to: [-2, 5],
            },
        ),
        (
            [&[5][..], &five, &five, &[3, 0, 0, 0], "aé".as_bytes()].concat(),
            Event::Typed {
                node: 5,
                run: 5,
                value: "aé".into(),
            },
        ),
        ([&[6][..], &five].concat(), Event::Submit(5)),
        (
            [&[7][..], &five, &[1]].concat(),
            Event::Focus { node: 5, on: true },
        ),
        (vec![8], Event::Back),
        (
            [&[11][..], &five, &[2, 0]].concat(),
            Event::Rests { node: 5, place: 2 },
        ),
        (
            [&[12][..], &five, &[2, 0]].concat(),
            Event::Link { node: 5, link: 2 },
        ),
        (
            [&[13][..], &five, &[1]].concat(),
            Event::Offer { node: 5, which: 1 },
        ),
        (
            [
                &[9][..],
                &five,
                &five,
                &half,
                &one,
                &[0; 4],
                &five,
                &[0; 4],
                &five,
                &five,
                &[1, 0, 1],
                &five,
            ]
            .concat(),
            Event::Window(window),
        ),
        (
            [&[10][..], &five, &five, &five].concat(),
            Event::Pictured {
                node: 5,
                size: Some([5, 5]),
            },
        ),
        (
            [&[10][..], &five, &[0; 8]].concat(),
            Event::Pictured {
                node: 5,
                size: None,
            },
        ),
        (
            [&[17][..], &five, &five, &[0; 4], &[1, 0, 0, 0], &[3, 1]].concat(),
            Event::Called {
                node: 5,
                function: 5,
                inputs: vec![drip_code::border::Value::Bool(true)],
            },
        ),
        (
            [&[18][..], &five, &[1, 0], &[1]].concat(),
            Event::Passed {
                node: 5,
                which: 1,
                past: true,
            },
        ),
    ]
}

#[test]
fn events_are_read_and_damaged_ones_refused() {
    let mut rng = Rng(9);
    let mut refused = 0;
    for (bytes, event) in events() {
        assert_eq!(Event::read(&bytes), Ok(event));
        for end in 0..bytes.len() {
            assert!(Event::read(&bytes[..end]).is_err());
        }
        assert_eq!(
            Event::read(&[&bytes[..], &[0]].concat()).map_err(|mistake| mistake.at),
            Err(bytes.len())
        );
        for _ in 0..20_000 {
            let mut damaged = bytes.clone();
            for _ in 0..1 + rng.below(3) {
                let at = rng.below(damaged.len());
                damaged[at] = rng.below(256) as u8;
            }
            refused += usize::from(Event::read(&damaged).is_err());
        }
    }
    assert!(refused > 10_000);
    let bad: [&[u8]; 6] = [
        &[7, 5, 0, 0, 0, 2],                                     // a bool
        &[3, 5, 0, 0, 0, 4],                                     // a state
        &[5, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0xff],          // UTF-8
        &[5, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 1], // a length
        &[10, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],               // a picture 0 wide
        &[11],
    ];
    bad.iter()
        .for_each(|bytes| assert!(Event::read(bytes).is_err(), "{bytes:?}"));
}

/// `cargo test --release -p drip-engine -- --ignored --nocapture speed`
#[test]
#[ignore = "a measurement"]
fn speed() {
    use std::hint::black_box;
    use std::time::{Duration, Instant};
    fn best(rounds: usize, mut round: impl FnMut() -> Duration) -> f64 {
        (0..rounds).map(|_| round()).min().unwrap().as_secs_f64() * 1e6
    }
    // Answers that cost next to nothing, so that the times are those of the engine.
    fn quick(block: &[u8]) -> Vec<u8> {
        let count = u32::from_le_bytes(block[..4].try_into().unwrap()) as usize;
        write_answers(&vec![[700, 40, 30, 1]; count])
    }
    let build = best(30, || {
        let start = Instant::now();
        black_box(many_rows(1000));
        start.elapsed()
    });
    let layout = best(30, || {
        let (mut tree, ..) = many_rows(1000);
        let start = Instant::now();
        tree.layout(&mut quick).unwrap();
        start.elapsed()
    });
    let again = best(30, || {
        // Every text is known, so this is only the working out.
        let (mut tree, ..) = many_rows(1000);
        tree.layout(&mut quick).unwrap();
        tree.forget();
        let start = Instant::now();
        tree.layout(&mut quick).unwrap();
        start.elapsed()
    });
    let mut bytes = 0;
    let write = best(30, || {
        let (mut tree, ..) = many_rows(1000);
        tree.layout(&mut quick).unwrap();
        let start = Instant::now();
        bytes = black_box(tree.present(&mut quick).unwrap()).len();
        start.elapsed()
    });
    println!(
        "first, 1,000 rows of 8 nodes: build {build:.0} µs, layout {layout:.0} µs, layout with known texts {again:.0} µs, write {write:.0} µs, {bytes} bytes"
    );

    for count in [100, 1000] {
        let (mut tree, titles, _) = many_rows(count);
        tree.present(&mut quick).unwrap();
        let (mut i, mut visits) = (0, 0);
        let text = best(2000, || {
            i += 1;
            tree.set_content(titles[50], words(&format!("Text {i}")))
                .unwrap();
            let (start, before) = (Instant::now(), tree.visited());
            black_box(tree.present(&mut quick).unwrap());
            visits = tree.visited() - before;
            start.elapsed()
        });
        println!("one new text in {count} rows: {text:.1} µs, {visits} visits");
    }

    for count in [1000, 100_000] {
        let mut tree = window(1080, 2400);
        let scroll = put(
            &mut tree,
            WINDOW,
            DOWN,
            Values {
                gap: 12.0,
                ..sized(FILL, FILL)
            },
        );
        let mut list = List::new(&tree, scroll, count, 100).unwrap();
        let mut making = Duration::MAX;
        let make = &mut |tree: &mut Tree, row: usize, id: Id| {
            let start = Instant::now();
            row_of_eight(tree, id, row);
            making = making.min(start.elapsed());
        };
        list.update(&mut tree, make, &mut quick).unwrap();
        tree.present(&mut quick).unwrap();
        let (mut y, mut visits, mut writing) = (0, 0, Duration::MAX);
        let row = tree.size(list.row(0).unwrap()).unwrap()[Y] + 12;
        let scroll = best(500, || {
            y += row;
            let (start, before) = (Instant::now(), tree.visited());
            list.scrolled(&tree, [0, y]);
            list.update(&mut tree, make, &mut quick).unwrap();
            let written = Instant::now();
            black_box(tree.present(&mut quick).unwrap());
            writing = writing.min(written.elapsed());
            visits = tree.visited() - before;
            start.elapsed()
        });
        let writing = writing.as_secs_f64() * 1e6;
        let (rows, making) = (list.made().len(), making.as_secs_f64() * 1e6);
        println!(
            "scrolling by one row of {count}: {scroll:.1} µs, {making:.1} of them for making it and {writing:.1} for writing, {visits} visits, {rows} rows in the tree"
        );
    }
}

fn tap(id: Id) -> Vec<u8> {
    [&[1], &id.to_le_bytes()[..], &[0; 8]].concat()
}

#[test]
fn an_event_reaches_only_the_node_it_was_for() {
    let mut tree = window(300, 300);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let card = |tree: &mut Tree| {
        let card = put(tree, WINDOW, Kind::Box, Values::default());
        tree.set_hears(card, hears::TAP).unwrap();
        card
    };
    let first = card(&mut tree);
    // The renderer doesn't have it yet, so this can't be about it.
    assert_eq!(tree.deliver(&tap(first)), Ok(None));
    tree.present(ruler).unwrap();
    assert_eq!(
        tree.deliver(&tap(first)),
        Ok(Some(Event::Tap {
            node: first,
            at: [0.0; 2]
        }))
    );
    // It is gone, and the next one is in its slot.
    tree.remove(first).unwrap();
    assert_eq!(tree.deliver(&tap(first)), Ok(None));
    tree.present(ruler).unwrap();
    let second = card(&mut tree);
    assert_eq!(slot(first), slot(second));
    tree.present(ruler).unwrap();
    assert_eq!(tree.deliver(&tap(first)), Ok(None));
    assert_eq!(
        tree.deliver(&tap(second)),
        Ok(Some(Event::Tap {
            node: second,
            at: [0.0; 2]
        }))
    );
    assert_eq!(tree.set_hears(first, 0), Err(Refused::NoNode));
    // The numbers come round without touching the slot of another node.
    let mut last = second;
    for _ in 0..5000 {
        tree.remove(last).unwrap();
        tree.present(ruler).unwrap();
        last = card(&mut tree);
        tree.present(ruler).unwrap();
        assert_eq!(slot(last), slot(first));
    }
    assert_eq!(
        tree.deliver(&tap(last)),
        Ok(Some(Event::Tap {
            node: last,
            at: [0.0; 2]
        }))
    );

    tree.set_hears(last, hears::LONG).unwrap();
    assert_eq!(tree.deliver(&tap(last)), Ok(None));
    assert_eq!(tree.deliver(&[8]), Ok(Some(Event::Back)));
    assert!(tree.deliver(&[8, 0]).is_err());
}

#[test]
fn what_the_renderer_knows_already_is_taken_over() {
    let mut tree = Tree::new();
    let mut screen = Screen::new();
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let bytes = |parts: &[&[u8]]| parts.concat();
    let int = i32::to_le_bytes;
    let sizes = [int(500), int(700)].concat();
    let window = bytes(&[
        &[9],
        &sizes,
        &2f32.to_le_bytes(),
        &1f32.to_le_bytes(),
        &[0; 20],
        &[0; 3],
        &[0; 4],
    ]);
    assert!(matches!(
        tree.deliver(&window),
        Ok(Some(Event::Window(Window { width: 500, .. })))
    ));
    let column = put(&mut tree, WINDOW, Kind::Column, Values::default());
    let field = put_leaf(
        &mut tree,
        column,
        Content::Input(Input {
            lines: 1,
            ..Input::default()
        }),
        Values::default(),
    );
    let picture = Content::Image {
        source: "a".into(),
        fit: Fit::Fit,
        tint: Color::None,
        corners: [0.0; 4],
    };
    let values = Values {
        align: Some(Align::Start),
        ..Values::default()
    };
    tree.set_values(column, values).unwrap();
    let picture = put_leaf(&mut tree, column, picture, Values::default());
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(tree.size(WINDOW), Some([500, 700]));

    let typed = bytes(&[
        &[5],
        &field.to_le_bytes(),
        &int(1),
        &int(2),
        "ab".as_bytes(),
    ]);
    assert!(matches!(
        tree.deliver(&typed),
        Ok(Some(Event::Typed { run: 1, .. }))
    ));
    assert!(tree.present(ruler).unwrap().is_empty());
    let pictured = bytes(&[&[10], &picture.to_le_bytes(), &int(40), &int(30)]);
    assert!(matches!(
        tree.deliver(&pictured),
        Ok(Some(Event::Pictured { .. }))
    ));
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&picture].place[2..], [40, 30]);
    // A field can't be tapped. The renderer never says so.
    assert_eq!(tree.deliver(&tap(field)).map_err(|wrong| wrong.at), Err(1));
}

#[test]
fn the_screen_as_text() {
    let mut tree = window(300, 400);
    tree.set_colors(vec![1, 2]);
    let look = |fill| Look {
        fill,
        ..Look::default()
    };
    tree.set_look(WINDOW, Some(look(Color::Named(1)))).unwrap();
    let list = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    tree.set_hears(list, hears::SCROLLING).unwrap();
    let card = put(&mut tree, list, Kind::Column, padded(10.0, 0.0));
    tree.set_look(
        card,
        Some(Look {
            corners: [8.0; 4],
            opacity: 0.5,
            ..look(Color::Is(0xff00_ff00))
        }),
    )
    .unwrap();
    tree.set_hears(card, hears::TAP | hears::LONG).unwrap();
    let says = Says {
        role: Role::Button,
        state: 8,
        label: "Save it".into(),
        value: String::new(),
    };
    tree.set_says(card, Some(says)).unwrap();
    put_text(&mut tree, card, "Save \"it\"");
    let field = |kind, purpose, bits, value: &str| {
        Content::Input(Input {
            kind,
            purpose,
            bits,
            value: value.into(),
            hint: "Hint".into(),
            lines: 1,
            on: true,
            ..Input::default()
        })
    };
    let first = put_leaf(
        &mut tree,
        list,
        field(InputKind::Email, Purpose::UserName, 0, "a@b"),
        Values::default(),
    );
    put_leaf(
        &mut tree,
        list,
        field(InputKind::Text, Purpose::Password, Input::HIDDEN, "secret"),
        Values::default(),
    );
    tree.set_focus(first).unwrap();
    let mut screen = Screen::new();
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(
        screen.to_string(),
        "window fill=1
  scroll 0,0 300x400 down inside=300x400 at=0,0 hears=scrolling
    box 0,0 300x40 fill=#ff00ff00 corners=8 opacity=0.5 hears=tap,long role=button disabled says=\"Save it\"
      text 10,10 280x20 \"Save \\\"it\\\"\" size=16
    input 0,40 300x20 \"a@b\" hint=\"Hint\" kind=email for=username focus
    input 0,60 300x20 (a password) hint=\"Hint\" for=password
"
    );
}

/// Blocks of a random screen, one after the other. Each is only good after the ones before it.
fn random_blocks(rng: &mut Rng) -> Vec<Vec<u8>> {
    let mut tree = window(300, 400);
    let mut known = vec![WINDOW];
    let mut blocks = Vec::new();
    for round in 0..3 {
        for _ in 0..25 {
            random_change(&mut tree, rng, &mut known);
        }
        if round == 0 && rng.percent(40) {
            let from = put(
                &mut tree,
                WINDOW,
                Kind::Box,
                sized(Size::Fixed(40.0), Size::Fixed(20.0)),
            );
            let _ = tree.set_shared(from, Some(("t:s".into(), 1)));
            known.push(from);
        } else if round == 1
            && let Some(old) = known
                .iter()
                .copied()
                .find(|&id| tree.shared_key(id) == Some("t:s"))
        {
            let _ = tree.remove(old);
            known.retain(|&id| tree.known(id).is_ok());
            let to = put(
                &mut tree,
                WINDOW,
                Kind::Box,
                sized(Size::Fixed(80.0), Size::Fixed(40.0)),
            );
            let _ = tree.set_shared(to, Some(("t:s".into(), 1)));
            known.push(to);
        }
        let list = tree.nodes.iter().find(|node| {
            node.alive && matches!(node.kind, Some(Kind::Scroll { .. })) && node.parent != NOBODY
        });
        if let Some(id) = list.map(|node| node.id) {
            tree.scroll_to(id, [0, rng.below(90) as i32], true).unwrap();
            if rng.percent(50) {
                let _ = tree.set_marks(id, vec![(rng.below(200) as i32, rng.percent(50))]);
            }
        }
        if round == 1 && rng.percent(35) {
            let mut window_event = vec![9u8];
            window_event.extend(400i32.to_le_bytes());
            window_event.extend(800i32.to_le_bytes());
            window_event.extend(1.0f32.to_le_bytes());
            window_event.extend(1.0f32.to_le_bytes());
            for edge in [0i32, 20, 0, 10] {
                window_event.extend(edge.to_le_bytes());
            }
            window_event.extend(240i32.to_le_bytes());
            window_event.extend([0u8, 0, 0]);
            window_event.extend(400i32.to_le_bytes());
            let _ = tree.deliver(&window_event);
        }
        if rng.percent(35)
            && let Some(target) = known.iter().copied().find(|&id| {
                id != WINDOW
                    && tree.known(id).is_ok_and(|n| {
                        matches!(
                            tree.nodes[n].kind,
                            Some(Kind::Box | Kind::Column | Kind::Row | Kind::Stack)
                        )
                    })
            })
        {
            let first = vec![
                Step::Move([0.0, 0.0]),
                Step::Line([50.0, 0.0]),
                Step::Line([25.0, 50.0]),
                Step::Close,
            ];
            let second = if rng.percent(50) {
                vec![
                    Step::Move([0.0, 0.0]),
                    Step::Line([50.0, 0.0]),
                    Step::Line([50.0, 50.0]),
                    Step::Line([0.0, 50.0]),
                    Step::Close,
                ]
            } else {
                Vec::new()
            };
            let _ = tree.set_outline(
                target,
                Some(Outline {
                    at: 0.5,
                    first,
                    second,
                }),
            );
            if rng.percent(50) {
                let _ = tree.set_follows(
                    target,
                    vec![Follow {
                        what: Changes::Outline,
                        along: Along::Time(1),
                        again: false,
                        points: vec![[0.0, 0.0], [300.0, 1.0]],
                    }],
                );
            }
        }
        tree.set_focus(rng.pick(&known)).unwrap();
        let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
        blocks.push(tree.present(ruler).unwrap());
    }
    blocks
}

fn damage(block: &mut Vec<u8>, rng: &mut Rng) {
    for _ in 0..rng.below(3) {
        if block.is_empty() {
            return;
        }
        let at = rng.below(block.len());
        match rng.below(6) {
            0 => block.truncate(at),
            // Close to what was there, so that other nodes and sizes are hit, too.
            1..4 => block[at] = block[at].wrapping_add(rng.pick(&[1, 2, 255])),
            _ => block[at] = rng.below(256) as u8,
        }
    }
}

/// Some screens with damage in the last block. For each one: how many blocks, each with its size, and whether all are good.
/// `tools/android-test` gives this to the renderer on the phone, which has to say the same.
fn verdicts(count: usize) -> (Vec<u8>, usize) {
    let mut rng = Rng(3);
    let (mut out, mut good) = (Vec::new(), 0);
    for _ in 0..count {
        let mut blocks = random_blocks(&mut rng);
        blocks.retain(|block| !block.is_empty());
        if let Some(last) = blocks.last_mut() {
            damage(last, &mut rng);
        }
        blocks.retain(|block| !block.is_empty());
        let mut screen = Screen::new();
        screen.phones = Some(vec!["map".into()]);
        let fine = blocks.iter().all(|block| screen.apply(block).is_ok());
        good += usize::from(fine);
        blocks.put(&mut out);
        fine.put(&mut out);
    }
    (out, good)
}

#[test]
fn damaged_blocks_are_refused_and_do_no_harm() {
    let (_, good) = verdicts(2000);
    assert!((500..1500).contains(&good), "{good} of 2000 were good");
}

#[test]
fn scroll_by_comes_after_scroll_to_in_the_same_block() {
    let mut tree = window(300, 400);
    let scroll = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        sized(FILL, FILL),
    );
    tree.set_hears(scroll, hears::SCROLLING).unwrap();
    put(
        &mut tree,
        scroll,
        Kind::Box,
        sized(Size::Fixed(300.0), Size::Fixed(1000.0)),
    );
    let mut screen = Screen::new();
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let mut scrolled = vec![4];
    scrolled.extend(scroll.to_le_bytes());
    scrolled.extend(0i32.to_le_bytes());
    scrolled.extend(500i32.to_le_bytes());
    tree.deliver(&scrolled).unwrap();
    tree.begin_again();
    tree.shift(scroll, Y, -14);
    let mut next = Screen::new();
    next.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(next.nodes[&scroll].scrolled, [0, 486]);
}

#[test]
fn a_layout_from_outside_follows_the_display_size() {
    let mut tree = window(300, 400);
    let own = put(&mut tree, WINDOW, Kind::Own, Values::default());
    let fills = Values {
        size: [FILL, Size::Fit],
        ..Values::default()
    };
    let part = put(&mut tree, own, Kind::Box, fills);
    let mut ruler = Ruler::default();
    // The same pixels are fewer units each time, and the part takes all of them.
    for unit in [1.0, 2.0, 3.0] {
        tree.set_window(300, 400, unit, false);
        tree.layout(&mut ruler).unwrap();
        assert_eq!(tree.size(part).unwrap()[X], 300, "{unit}");
    }
}

#[test]
fn widest_word_is_only_asked_under_own_layout() {
    let mut tree = window(400, 600);
    let root = put(&mut tree, WINDOW, Kind::Column, Values::default());
    let outside = put_text(&mut tree, root, "outside text");
    let own = put(&mut tree, root, Kind::Own, Values::default());
    let inside = put_text(&mut tree, own, "inside extraordinary");
    let _ = (outside, inside);

    struct Probe {
        ruler: Ruler,
        word_questions: Vec<String>,
    }
    impl Measure for Probe {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            for (width, p) in read_questions(questions).unwrap() {
                if width == -2 {
                    self.word_questions
                        .push(p.pieces.iter().map(|it| it.text.as_str()).collect());
                }
            }
            self.ruler.measure(questions)
        }
        fn place(&mut self, _: Id, _: bool, area: super::own::Area) -> Option<super::own::Placed> {
            let parts = area.parts.iter().map(|it| [0.0, it.wants]).collect();
            Some(super::own::Placed { parts, size: 0.0 })
        }
    }
    let mut probe = Probe {
        ruler: Ruler::default(),
        word_questions: Vec::new(),
    };
    tree.layout(&mut probe).unwrap();
    assert_eq!(probe.word_questions, ["inside extraordinary"]);
    // Batched in the initial measure call (plus 0 extra calls when texts fit).
    assert_eq!(probe.ruler.calls, 1);
}

/// `VERDICTS=file cargo test -p drip-engine -- --ignored write_verdicts`
#[test]
#[ignore = "writes a file for the tests on the phone"]
fn write_verdicts() {
    std::fs::write(std::env::var("VERDICTS").unwrap(), verdicts(1500).0).unwrap();
}

#[test]
fn share_change_pairs_and_validates() {
    let mut tree = window(400, 800);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let m = tree.motion_for(Motion::Time {
        ms: 300.0,
        curve: [0.25, 0.1, 0.25, 1.0],
    });
    let from = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        sized(Size::Fixed(100.0), Size::Fixed(40.0)),
    );
    tree.set_shared(from, Some(("t:hero".into(), m))).unwrap();
    tree.set_ways(
        from,
        Ways {
            enter: Way::Fade,
            exit: Way::Fade,
            motion: m,
        },
    )
    .unwrap();
    let mut screen = Screen::new();
    let first = tree.present(ruler).unwrap();
    screen.apply(&first).unwrap();
    assert!(screen.shared.is_empty());

    // Remove `from` and add `to` with the same key in one redraw.
    tree.goes(from).unwrap();
    tree.remove(from).unwrap();
    let to = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        sized(Size::Fixed(200.0), Size::Fixed(80.0)),
    );
    tree.set_shared(to, Some(("t:hero".into(), m))).unwrap();
    tree.comes(to).unwrap();
    tree.set_ways(
        to,
        Ways {
            enter: Way::Fade,
            exit: Way::Fade,
            motion: m,
        },
    )
    .unwrap();
    let second = tree.present(ruler).unwrap();
    screen.apply(&second).unwrap();
    assert_eq!(screen.shared, vec![(to, from, m, 0)]);
    // `from` was dropped right away (exit suppressed) and `to` exists.
    assert!(!screen.nodes.contains_key(&from));
    assert!(screen.nodes.contains_key(&to));
    assert_eq!(tree.next_end(), None);

    // Invalid `share` bytes must be refused identically to Kotlin.
    let mut bad_self = vec![1, change::SHARE];
    to.put(&mut bad_self);
    to.put(&mut bad_self);
    0u16.put(&mut bad_self);
    0u8.put(&mut bad_self);
    assert!(screen.apply(&bad_self).is_err());

    let mut bad_window = vec![1, change::SHARE];
    WINDOW.put(&mut bad_window);
    to.put(&mut bad_window);
    0u16.put(&mut bad_window);
    0u8.put(&mut bad_window);
    assert!(screen.apply(&bad_window).is_err());

    let mut bad_along = vec![1, change::SHARE];
    let other = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        sized(Size::Fixed(20.0), Size::Fixed(20.0)),
    );
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    other.put(&mut bad_along);
    to.put(&mut bad_along);
    0u16.put(&mut bad_along);
    2u8.put(&mut bad_along);
    assert!(screen.apply(&bad_along).is_err());

    let mut preview = bad_along;
    *preview.last_mut().unwrap() = 0;
    assert!(screen.apply(&preview).is_err(), "plain source stayed");
    *preview.last_mut().unwrap() = 1;
    screen.apply(&preview).unwrap();
    assert_eq!(screen.shared, [(other, to, 0, 1)]);
    change::DROP.put(&mut preview);
    to.put(&mut preview);
    assert!(screen.apply(&preview).is_err(), "preview source dropped");
}

#[test]
fn above_flights_emits_only_when_set_or_changed_and_refuses_bad_bytes() {
    let mut tree = Tree::new();
    tree.set_window(300, 400, 1.0, false);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);

    // A default box emits zero ABOVE_FLIGHTS wire bytes.
    let plain = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        sized(Size::Fixed(100.0), Size::Fixed(40.0)),
    );
    let bar = put(
        &mut tree,
        WINDOW,
        Kind::Row,
        sized(Size::Fixed(300.0), Size::Fixed(56.0)),
    );
    let label = put(
        &mut tree,
        bar,
        Kind::Space,
        sized(Size::Fixed(10.0), Size::Fixed(10.0)),
    );
    let mut screen = Screen::new();
    let first = tree.present(ruler).unwrap();
    screen.apply(&first).unwrap();
    assert!(!screen.nodes[&plain].above_flights);
    assert!(!screen.nodes.contains_key(&bar));

    // Setting above_flights on a plain Row materializes it and emits ABOVE_FLIGHTS = true.
    tree.set_above_flights(bar, true).unwrap();
    let second = tree.present(ruler).unwrap();
    screen.apply(&second).unwrap();
    assert!(screen.nodes[&bar].above_flights);
    // Unchanged redraw emits nothing.
    assert!(tree.present(ruler).unwrap().is_empty());

    // Toggling off emits ABOVE_FLIGHTS = false.
    tree.set_above_flights(bar, false).unwrap();
    let third = tree.present(ruler).unwrap();
    assert!(!third.is_empty());
    screen.apply(&third).unwrap();
    assert!(!screen.nodes[&bar].above_flights);

    // Non-box nodes and window are refused on Tree and on the wire.
    assert_eq!(
        tree.set_above_flights(WINDOW, true),
        Err(Refused::OtherPart)
    );
    let leaf = tree.add_leaf(Content::Text(Paragraph::default()));
    tree.insert(WINDOW, usize::MAX, leaf).unwrap();
    let scroll = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        Values::default(),
    );
    assert_eq!(tree.set_above_flights(leaf, true), Err(Refused::OtherPart));
    assert_eq!(
        tree.set_above_flights(scroll, true),
        Err(Refused::OtherPart)
    );
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let _ = label;

    for (node, val) in [(WINDOW, 1u8), (leaf, 1u8), (scroll, 1u8), (bar, 2u8)] {
        let mut bad = vec![1, change::ABOVE_FLIGHTS];
        node.put(&mut bad);
        val.put(&mut bad);
        assert!(screen.apply(&bad).is_err(), "node={node} val={val}");
    }
}

#[test]
fn a_bar_that_goes_along_is_where_the_renderer_left_it() {
    let mut tree = Tree::new();
    tree.set_window(300, 400, 1.0, false);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    let list = put(
        &mut tree,
        page,
        Kind::Scroll { across: false },
        sized(FILL, FILL),
    );
    assert_eq!(
        tree.set_slip(list, 74.0, false, false, false),
        Err(Refused::OtherPart)
    );
    assert_eq!(
        tree.set_slip(WINDOW, 74.0, false, false, false),
        Err(Refused::OtherPart)
    );
    tree.set_slip(page, 74.0, false, false, false).unwrap();
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&page].slip, 74.0);
    let slipped = |node: Id, away| [&[19][..], &node.to_le_bytes(), &[u8::from(away)]].concat();
    // No script hears of it, and there is nothing to draw.
    assert_eq!(tree.deliver(&slipped(page, true)), Ok(None));
    assert!(tree.is_slipped(page));
    assert!(tree.present(ruler).unwrap().is_empty());
    assert!(tree.deliver(&slipped(list, true)).is_err());
    // A page that leaves and comes again is made anew.
    tree.remove(page).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes.contains_key(&page));
    // Brought back, it goes out once.
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    tree.set_slip(page, 74.0, true, true, true).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(screen.nodes[&page].slipped);
    assert!(screen.nodes[&page].slip_first);
    assert!(screen.nodes[&page].slip_stay);
    let mut flags = vec![1, change::SLIP];
    page.put(&mut flags);
    74.0f32.put(&mut flags);
    2u8.put(&mut flags);
    3u8.put(&mut flags);
    screen.apply(&flags).unwrap();
    assert!(!screen.nodes[&page].slipped);
    assert!(screen.nodes[&page].slip_first);
    assert!(screen.nodes[&page].slip_stay);
    tree.show_slip(page);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes[&page].slipped);
    assert!(tree.present(ruler).unwrap().is_empty());
    // Nothing else is allowed on the way to the renderer.
    for (node, height, place, flags) in [
        (WINDOW, 1.0f32, 0u8, 0u8),
        (page, -1.0, 0, 0),
        (page, f32::NAN, 0, 0),
        (page, 1.0, 3, 0),
        (page, 1.0, 0, 4),
    ] {
        let mut block = vec![1, change::SLIP];
        node.put(&mut block);
        block.extend(height.to_le_bytes());
        place.put(&mut block);
        flags.put(&mut block);
        assert!(screen.apply(&block).is_err(), "{height} {place} {flags}");
    }
}

#[test]
fn marks_and_passed_validate_and_sync() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let scroll = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    let box_id = put(
        &mut tree,
        scroll,
        Kind::Box,
        sized(FILL, Size::Fixed(1000.0)),
    );
    assert_eq!(
        tree.set_marks(box_id, vec![(100, false)]),
        Err(Refused::OtherPart)
    );
    tree.set_marks(scroll, vec![(120, false), (0, false)])
        .unwrap();
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&scroll].marks, vec![(120, false), (0, false)]);

    // Delivering `passed` syncs the engine's sent table so the next `present` is empty.
    let mut passed = vec![18];
    passed.extend(scroll.to_le_bytes());
    passed.extend(0u16.to_le_bytes());
    passed.push(1);
    assert_eq!(
        tree.deliver(&passed),
        Ok(Some(Event::Passed {
            node: scroll,
            which: 0,
            past: true,
        }))
    );
    assert!(tree.present(ruler).unwrap().is_empty());

    // Out-of-range mark index is ignored; non-scroll node is refused.
    let mut oob = vec![18];
    oob.extend(scroll.to_le_bytes());
    oob.extend(5u16.to_le_bytes());
    oob.push(1);
    assert_eq!(tree.deliver(&oob), Ok(None));

    let mut wrong_node = vec![18];
    wrong_node.extend(box_id.to_le_bytes());
    wrong_node.extend(0u16.to_le_bytes());
    wrong_node.push(1);
    assert!(tree.deliver(&wrong_node).is_err());

    // Below 0 is how far a turn has to go. Nothing is further than a place can be, either way.
    for (place, good) in [(-24, true), (-FAR - 1, false), (FAR + 1, false)] {
        let mut marks = vec![1, change::MARKS];
        scroll.put(&mut marks);
        1u16.put(&mut marks);
        place.put(&mut marks);
        false.put(&mut marks);
        assert_eq!(screen.apply(&marks).is_ok(), good, "{place}");
    }
}

#[test]
fn cross_share_plain_pairs_fades_and_checks_visibility() {
    let mut tree = window(400, 800);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let m = tree.motion_for(Motion::Time {
        ms: 300.0,
        curve: [0.25, 0.1, 0.25, 1.0],
    });
    let fade = tree.motion_for(Motion::Time {
        ms: 200.0,
        curve: [0.25, 0.1, 0.25, 1.0],
    });
    let page1 = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    let scroll1 = put(
        &mut tree,
        page1,
        Kind::Scroll { across: false },
        sized(FILL, FILL),
    );
    let near1 = put(
        &mut tree,
        scroll1,
        Kind::Box,
        sized(Size::Fixed(120.0), Size::Fixed(60.0)),
    );
    let _spacer = put(
        &mut tree,
        scroll1,
        Kind::Box,
        sized(FILL, Size::Fixed(2000.0)),
    );
    let far1 = put(
        &mut tree,
        scroll1,
        Kind::Box,
        sized(Size::Fixed(120.0), Size::Fixed(60.0)),
    );
    tree.set_shared_in(near1, Some((1, "t:near".into(), m)))
        .unwrap();
    tree.set_shared_in(far1, Some((1, "t:far".into(), m)))
        .unwrap();
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();

    // Switch page 1 -> page 2: `near` is in sight and pairs; `far` is scrolled out of sight and does not.
    tree.remove(page1).unwrap();
    let page2 = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    let near2 = put(
        &mut tree,
        page2,
        Kind::Box,
        sized(Size::Fixed(260.0), Size::Fixed(140.0)),
    );
    let far2 = put(
        &mut tree,
        page2,
        Kind::Box,
        sized(Size::Fixed(260.0), Size::Fixed(140.0)),
    );
    tree.set_shared_in(near2, Some((2, "t:near".into(), m)))
        .unwrap();
    tree.set_shared_in(far2, Some((2, "t:far".into(), m)))
        .unwrap();
    tree.set_cross_share(CrossShare::Plain {
        from: 1,
        to: 2,
        from_root: Some(page1),
        to_root: Some(page2),
        fade_motion: fade,
        page: PageMove::None,
    });
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.shared, vec![(near2, near1, m, 0)]);
    // `page1` stays alive fading out with HIDDEN|DISABLED says (24), and `near1` was dropped immediately.
    assert!(screen.nodes.contains_key(&page1));
    assert_eq!(screen.nodes[&page1].says.state, 24);
    assert!(!screen.nodes.contains_key(&near1));
    assert!(screen.nodes.contains_key(&near2));

    // Mid-fade switch page 2 -> page 3 drops stale fading `page1` immediately.
    tree.remove(page2).unwrap();
    let page3 = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    let near3 = put(
        &mut tree,
        page3,
        Kind::Box,
        sized(Size::Fixed(120.0), Size::Fixed(60.0)),
    );
    tree.set_shared_in(near3, Some((3, "t:near".into(), m)))
        .unwrap();
    tree.set_cross_share(CrossShare::Plain {
        from: 2,
        to: 3,
        from_root: Some(page2),
        to_root: Some(page3),
        fade_motion: fade,
        page: PageMove::None,
    });
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.shared, vec![(near3, near2, m, 0)]);
    assert!(
        !screen.nodes.contains_key(&page1),
        "stale fading page1 dropped"
    );
    assert!(screen.nodes.contains_key(&page2), "new fading page2 kept");
}

#[test]
fn a_departing_page_is_gone_when_the_first_shared_part_lands() {
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    // The flights, how long the screens take, and when the old page has to be gone.
    for (flights, screens, gone) in [
        ([200.0, 200.0], 400.0, 200),
        ([300.0, 150.0], 400.0, 150),
        ([500.0, 600.0], 400.0, 400),
    ] {
        let mut tree = window(400, 800);
        let mut motion = |ms| {
            let curve = [0.25, 0.1, 0.25, 1.0];
            tree.motion_for(Motion::Time { ms, curve })
        };
        let flights = flights.map(&mut motion);
        let fade_motion = motion(screens);
        let page = |tree: &mut Tree, scope| {
            let page = put(tree, WINDOW, DOWN, sized(FILL, FILL));
            for (key, motion) in ["t:a", "t:b"].into_iter().zip(flights) {
                let part = put(tree, page, Kind::Box, sized(FILL, Size::Fixed(60.0)));
                tree.set_shared_in(part, Some((scope, key.into(), motion)))
                    .unwrap();
            }
            page
        };
        let mut screen = Screen::new();
        let mut old = page(&mut tree, 1);
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        // There, and back while nothing flies any more.
        for (from, to, at) in [(1, 2, 0), (2, 1, 1_000)] {
            tree.set_now(at);
            tree.remove(old).unwrap();
            let new = page(&mut tree, to);
            tree.set_cross_share(CrossShare::Plain {
                from,
                to,
                from_root: Some(old),
                to_root: Some(new),
                fade_motion,
                page: PageMove::None,
            });
            screen.apply(&tree.present(ruler).unwrap()).unwrap();
            assert_eq!(screen.shared.len(), 2);
            for (now, there) in [(gone - 1, true), (gone, false)] {
                tree.set_now(at + now);
                screen.apply(&tree.present(ruler).unwrap()).unwrap();
                assert_eq!(screen.nodes.contains_key(&old), there, "{now} of {gone}");
            }
            old = new;
        }
    }
}

#[test]
fn shared_preview_replaces_only_the_changed_partner() {
    let mut tree = window(400, 800);
    let mut screen = Screen::new();
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let m = tree.motion_for(Motion::Time {
        ms: 300.0,
        curve: [0.25, 0.1, 0.25, 1.0],
    });
    let add = |tree: &mut Tree, scope, key: &str| {
        let id = put(tree, WINDOW, Kind::Box, sized(FILL, Size::Fixed(40.0)));
        tree.set_shared_in(id, Some((scope, key.into(), m)))
            .unwrap();
        id
    };
    let a = add(&mut tree, 2, "a");
    let b = add(&mut tree, 2, "b");
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let row = add(&mut tree, 1, "a");
    let other = add(&mut tree, 1, "b");
    let peek = CrossShare::Peek { from: 2, to: 1 };
    tree.set_cross_share(peek);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.shared, [(row, a, m, 1), (other, b, m, 1)]);

    tree.remove(row).unwrap();
    let next = add(&mut tree, 1, "a");
    tree.set_cross_share(peek);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.shared, [(next, a, m, 1)]);
    assert!(!screen.nodes.contains_key(&row));
    tree.remove(a).unwrap();
    tree.remove(b).unwrap();
    tree.set_cross_share(CrossShare::Plain {
        from: 2,
        to: 1,
        from_root: None,
        to_root: None,
        fade_motion: 0,
        page: PageMove::None,
    });
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.shared.len(), 2);
    assert!(screen.shared.contains(&(next, a, m, 0)));
    assert!(screen.shared.contains(&(other, b, m, 0)));
}

#[test]
fn scroll_to_ways_validate() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let scroll = put(&mut tree, WINDOW, DOWN, sized(FILL, FILL));
    put(
        &mut tree,
        scroll,
        Kind::Box,
        sized(FILL, Size::Fixed(1200.0)),
    );
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    for (way, y) in [
        (ScrollWay::Jump, 100),
        (ScrollWay::Smooth, 250),
        (ScrollWay::Refine, 320),
    ] {
        tree.scroll_to_way(scroll, [0, y], way).unwrap();
        screen.apply(&tree.present(ruler).unwrap()).unwrap();
        assert_eq!(screen.nodes[&scroll].scrolled, [0, y]);
    }
    let mut bad = vec![1, change::SCROLL_TO];
    scroll.put(&mut bad);
    [0i32, 100].put(&mut bad);
    3u8.put(&mut bad);
    assert!(screen.apply(&bad).is_err());
}

#[test]
fn scale_change_validates_and_replays_on_bare() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.scale, None);

    tree.set_scale(2.55, 1.18);
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.scale, Some([2.55, 1.18]));

    // Calling set_scale with the same values produces an empty block.
    tree.set_scale(2.55, 1.18);
    assert!(tree.present(ruler).unwrap().is_empty());

    // After begin_again, scale is replayed in the bare block.
    tree.begin_again();
    let mut fresh = Screen::new();
    fresh.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(fresh.scale, Some([2.55, 1.18]));

    // Invalid (zero, negative, NaN, out-of-range) scale values are refused.
    for (unit, font) in [
        (0.0f32, 1.0f32),
        (-1.0, 1.0),
        (100.5, 1.0),
        (1.0, 0.0),
        (1.0, 100.5),
        (f32::NAN, 1.0),
    ] {
        let mut bad = vec![1, change::SCALE];
        unit.put(&mut bad);
        font.put(&mut bad);
        assert!(screen.apply(&bad).is_err(), "accepted ({unit}, {font})");
    }
}

#[test]
fn canvas_gradients_dashes_and_border_dash_round_trip_and_validate() {
    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    tree.set_colors([0xff1f_5ae0, 0xff1b_7f4b, 0xffc0_322b]);
    let box_id = put(&mut tree, WINDOW, Kind::Box, sized(FILL, Size::Fixed(80.0)));
    tree.set_look(
        box_id,
        Some(Look {
            border: 2.0,
            border_color: Color::Named(0),
            border_dash: 6.0,
            ..Look::default()
        }),
    )
    .unwrap();
    let shapes = vec![
        Shape {
            form: Form::Rectangle([0.0, 0.0, 100.0, 60.0, 8.0]),
            fill: Color::None,
            line: Color::None,
            width: 2.0,
            round: false,
            fill_gradient: Gradient::Linear {
                points: [0.0, 0.0, 100.0, 60.0],
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: Color::Named(0),
                    },
                    Stop {
                        at: 1.0,
                        color: Color::Named(1),
                    },
                ],
            },
            line_gradient: Gradient::None,
            dash: Dash(vec![6.0, 4.0]),
        },
        Shape {
            form: Form::Circle([50.0, 50.0, 30.0]),
            fill: Color::None,
            line: Color::None,
            width: 4.0,
            round: true,
            fill_gradient: Gradient::Radial {
                center: [50.0, 50.0],
                radius: 30.0,
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: Color::Is(0xffff_ffff),
                    },
                    Stop {
                        at: 1.0,
                        color: Color::Named(0),
                    },
                ],
            },
            line_gradient: Gradient::Sweep {
                center: [50.0, 50.0],
                from: 150.0,
                by: 240.0,
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: Color::Named(1),
                    },
                    Stop {
                        at: 0.5,
                        color: Color::Named(0),
                    },
                    Stop {
                        at: 1.0,
                        color: Color::Named(2),
                    },
                ],
            },
            dash: Dash::default(),
        },
    ];
    let canvas_id = put_leaf(
        &mut tree,
        WINDOW,
        Content::Canvas(shapes.clone()),
        Values::default(),
    );
    let mut screen = Screen::new();
    let block = tree.present(ruler).unwrap();
    screen.apply(&block).unwrap();
    assert_eq!(screen.nodes[&box_id].look.border_dash, 6.0);
    assert_eq!(
        screen.nodes[&canvas_id].content,
        Some(Content::Canvas(shapes))
    );

    // Invalid gradient and dash bytes are refused.
    let mut bad_grad = vec![1, change::CANVAS];
    canvas_id.put(&mut bad_grad);
    1u32.put(&mut bad_grad);
    Form::Line([0.0, 0.0, 10.0, 10.0]).put(&mut bad_grad);
    Color::None.put(&mut bad_grad);
    Color::None.put(&mut bad_grad);
    1.0f32.put(&mut bad_grad);
    false.put(&mut bad_grad);
    // Radial with radius 0
    2u8.put(&mut bad_grad);
    [0.0f32, 0.0, 0.0].put(&mut bad_grad);
    2u8.put(&mut bad_grad);
    0.0f32.put(&mut bad_grad);
    Color::Is(0xffff_0000).put(&mut bad_grad);
    1.0f32.put(&mut bad_grad);
    Color::Is(0xff00_00ff).put(&mut bad_grad);
    0u8.put(&mut bad_grad);
    0u8.put(&mut bad_grad);
    assert!(screen.apply(&bad_grad).is_err());

    let mut bad_dash = vec![1, change::CANVAS];
    canvas_id.put(&mut bad_dash);
    1u32.put(&mut bad_dash);
    Form::Line([0.0, 0.0, 10.0, 10.0]).put(&mut bad_dash);
    Color::None.put(&mut bad_dash);
    Color::Is(0xff00_0000).put(&mut bad_dash);
    1.0f32.put(&mut bad_dash);
    false.put(&mut bad_dash);
    0u8.put(&mut bad_dash);
    0u8.put(&mut bad_dash);
    // Odd dash count 3
    3u8.put(&mut bad_dash);
    [4.0f32, 2.0, 4.0].put(&mut bad_dash);
    assert!(screen.apply(&bad_dash).is_err());
}

#[test]
fn joined_wire_roundtrip_and_limits() {
    use super::wire::{Form, Joining, Shape, Step};

    let mut tree = window(200, 200);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();

    let first = vec![
        Step::Move([0.0, 0.0]),
        Step::Line([40.0, 0.0]),
        Step::Line([40.0, 40.0]),
        Step::Close,
    ];
    let second = vec![
        Step::Move([20.0, 20.0]),
        Step::Line([60.0, 20.0]),
        Step::Line([60.0, 60.0]),
        Step::Close,
    ];
    let shape = Shape {
        form: Form::Joined {
            first: first.clone(),
            joinings: vec![
                (Joining::And, second.clone()),
                (Joining::Without, second.clone()),
                (Joining::Common, second.clone()),
                (Joining::Either, second.clone()),
            ],
        },
        fill: Color::Is(0xff11_2233),
        line: Color::None,
        width: 0.0,
        round: false,
        fill_gradient: Gradient::None,
        line_gradient: Gradient::None,
        dash: Dash::default(),
    };
    let canvas_id = put_leaf(
        &mut tree,
        WINDOW,
        Content::Canvas(vec![shape.clone()]),
        Values::default(),
    );
    let bytes = tree.present(ruler).unwrap();
    screen.apply(&bytes).unwrap();
    let Content::Canvas(got) = screen.nodes[&canvas_id].content.as_ref().unwrap() else {
        panic!("expected canvas");
    };
    assert_eq!(got, &[shape]);

    let make_bad = |payload: &[u8]| {
        let mut buf = vec![1, change::CANVAS];
        canvas_id.put(&mut buf);
        1u32.put(&mut buf);
        5u8.put(&mut buf);
        buf.extend_from_slice(payload);
        Color::Is(0xff00_0000).put(&mut buf);
        Color::None.put(&mut buf);
        0.0f32.put(&mut buf);
        false.put(&mut buf);
        0u8.put(&mut buf);
        0u8.put(&mut buf);
        0u8.put(&mut buf);
        buf
    };

    // 0 operations refused
    let mut zero_ops = Vec::new();
    first.put(&mut zero_ops);
    0u8.put(&mut zero_ops);
    assert!(screen.apply(&make_bad(&zero_ops)).is_err());

    // 65 operations refused
    let mut too_many_ops = Vec::new();
    first.put(&mut too_many_ops);
    65u8.put(&mut too_many_ops);
    assert!(screen.apply(&make_bad(&too_many_ops)).is_err());

    // Unknown op kind 4 refused
    let mut bad_op = Vec::new();
    first.put(&mut bad_op);
    1u8.put(&mut bad_op);
    4u8.put(&mut bad_op);
    second.put(&mut bad_op);
    assert!(screen.apply(&make_bad(&bad_op)).is_err());

    // Step count > 50,000 refused
    let mut too_many_steps = Vec::new();
    50_001u32.put(&mut too_many_steps);
    assert!(screen.apply(&make_bad(&too_many_steps)).is_err());
}

#[test]
fn shaders_and_paints_wire_roundtrip_and_validation() {
    use super::wire::{ShaderFill, ShaderTrack, ShaderUniform};

    let mut tree = window(300, 400);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();

    // Without shaders, neither SHADERS nor PAINTS is emitted.
    let initial = tree.present(ruler).unwrap();
    screen.apply(&initial).unwrap();
    assert!(screen.shaders.is_empty());
    assert!(screen.paints.is_empty());

    let scroll = tree.add(Kind::Scroll { across: false });
    tree.set_values(scroll, sized(FILL, Size::Fixed(200.0)))
        .unwrap();
    tree.insert(WINDOW, 0, scroll).unwrap();
    let card = tree.add(Kind::Box);
    tree.set_values(card, sized(FILL, Size::Fixed(100.0)))
        .unwrap();
    tree.insert(scroll, 0, card).unwrap();

    tree.set_colors(vec![0xff11_2233, 0xff44_5566]);
    tree.set_shaders(vec!["half4 main(float2 p){return half4(1);}".into()], true);
    tree.set_paints(vec![ShaderFill {
        program: 0,
        fallback: Color::Named(0),
        uniforms: vec![
            ShaderUniform::Float(0.5),
            ShaderUniform::Color(Color::Named(1)),
            ShaderUniform::Track(ShaderTrack {
                along: Along::Scroll(scroll),
                again: false,
                points: vec![[0.0, 0.0], [100.0, 1.0]],
            }),
            ShaderUniform::Int(7),
        ],
    }]);
    tree.set_look(
        card,
        Some(Look {
            fill: Color::Shader(0),
            ..Look::default()
        }),
    )
    .unwrap();

    let block = tree.present(ruler).unwrap();
    screen.apply(&block).unwrap();
    assert_eq!(screen.shaders.len(), 1);
    assert!(screen.shaders_dev);
    assert_eq!(screen.paints.len(), 1);
    assert_eq!(screen.nodes[&card].look.fill, Color::Shader(0));

    // Replays cleanly after begin_again().
    tree.begin_again();
    let mut fresh = Screen::new();
    fresh.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(fresh.shaders.len(), 1);
    assert_eq!(fresh.paints.len(), 1);

    // Out-of-range program index is refused.
    let mut bad_prog = vec![1, change::PAINTS];
    1u16.put(&mut bad_prog);
    ShaderFill {
        program: 5,
        fallback: Color::Is(0xff00_0000),
        uniforms: vec![],
    }
    .put(&mut bad_prog);
    assert!(screen.apply(&bad_prog).is_err());

    // Shader track referencing a non-scroll node with Along::Scroll is refused.
    let mut bad_track = vec![1, change::PAINTS];
    1u16.put(&mut bad_track);
    ShaderFill {
        program: 0,
        fallback: Color::Is(0xff00_0000),
        uniforms: vec![ShaderUniform::Track(ShaderTrack {
            along: Along::Scroll(card),
            again: false,
            points: vec![[0.0, 0.0], [10.0, 1.0]],
        })],
    }
    .put(&mut bad_track);
    assert!(screen.apply(&bad_track).is_err());

    // Color::Shader(99) out of paints bounds is refused.
    let mut bad_paint_ref = vec![1, change::LOOK];
    card.put(&mut bad_paint_ref);
    Look {
        fill: Color::Shader(99),
        ..Look::default()
    }
    .put(&mut bad_paint_ref);
    0u16.put(&mut bad_paint_ref);
    assert!(screen.apply(&bad_paint_ref).is_err());

    // Nested Color::Shader inside ShaderFill fallback is refused.
    let mut bad_nested = vec![1, change::PAINTS];
    1u16.put(&mut bad_nested);
    0u16.put(&mut bad_nested); // program 0
    3u8.put(&mut bad_nested); // Color kind 3 (Shader) in fallback!
    0u32.put(&mut bad_nested);
    0u8.put(&mut bad_nested); // 0 uniforms
    assert!(screen.apply(&bad_nested).is_err());
}

#[test]
fn a_count_arrives_and_a_bad_one_is_refused() {
    let mut tree = window(400, 800);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let motion = tree.motion_for(Motion::Time {
        ms: 400.0,
        curve: [0.25, 0.1, 0.25, 1.0],
    });
    let count = Count {
        motion,
        to: 85.5,
        decimals: 1,
        digits: "0123456789".into(),
        point: ".".into(),
        after: "%".into(),
        ..Count::default()
    };
    let Content::Text(words) = words("85.5%") else {
        unreachable!()
    };
    let content = Content::Counting {
        words: words.clone(),
        reach: Reach::new(&tree, &count, None),
        count: Box::new(count.clone()),
    };
    let node = put_leaf(&mut tree, WINDOW, content, Values::default());
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    let Some(Content::Counting {
        words: w, count: c, ..
    }) = &screen.nodes[&node].content
    else {
        panic!("{:?}", screen.nodes[&node].content);
    };
    assert_eq!((w, &**c), (&words, &count));

    let mut refuses = |change: &dyn Fn(&mut Count)| {
        let mut bad = count.clone();
        change(&mut bad);
        let mut block = vec![1, change::COUNTING];
        node.put(&mut block);
        words.put(&mut block);
        bad.put(&mut block);
        screen.apply(&block).is_err()
    };
    assert!(!refuses(&|_| {}));
    assert!(refuses(&|it| it.motion = 99));
    assert!(refuses(&|it| it.digits = "01234".into()));
}

#[test]
fn own_layout_gets_definite_room_even_when_it_equals_wants() {
    struct EqualRoom {
        ruler: Ruler,
        calls: Vec<(bool, Option<f64>)>,
    }
    impl Measure for EqualRoom {
        fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
            self.ruler.measure(questions)
        }
        fn place(
            &mut self,
            _: Id,
            down: bool,
            area: super::own::Area,
        ) -> Option<super::own::Placed> {
            self.calls.push((down, area.room));
            let Some(room) = area.room else {
                return Some(super::own::Placed {
                    parts: vec![[0.0, 0.0]; area.parts.len()],
                    size: 200.0,
                });
            };
            let n = area.parts.len().max(1) as f64;
            let each = room / n;
            let parts = (0..area.parts.len())
                .map(|i| [i as f64 * each, each])
                .collect();
            Some(super::own::Placed { parts, size: room })
        }
    }

    for unit in [1.0, 2.0] {
        for holder in [Kind::Column, Kind::Row] {
            let mut tree = Tree::new();
            tree.set_window((400.0 * unit) as i32, (400.0 * unit) as i32, unit, false);
            let parent = put(&mut tree, WINDOW, holder, Values::default());
            let own = put(&mut tree, parent, Kind::Own, Values::default());
            let first = put(&mut tree, own, Kind::Box, Values::default());
            let second = put(&mut tree, own, Kind::Box, Values::default());

            let mut probe = EqualRoom {
                ruler: Ruler::default(),
                calls: Vec::new(),
            };
            tree.layout(&mut probe).unwrap();
            let half = (100.0 * unit) as i32;
            let expected = if holder == Kind::Row {
                [half, half]
            } else {
                [(200.0 * unit) as i32, half]
            };
            assert_eq!(
                tree.size(first).unwrap(),
                expected,
                "{holder:?} unit {unit}"
            );
            assert_eq!(
                tree.size(second).unwrap(),
                expected,
                "{holder:?} unit {unit}"
            );
            let expected_x = if holder == Kind::Row { 200.0 } else { 400.0 };
            assert!(
                probe.calls.contains(&(false, Some(expected_x))),
                "{:?}",
                probe.calls
            );
            assert!(
                probe.calls.contains(&(true, Some(200.0))),
                "{:?}",
                probe.calls
            );

            // Caching still avoids redundant calls when nothing changes.
            let before = probe.calls.len();
            tree.layout(&mut probe).unwrap();
            assert_eq!(probe.calls.len(), before);
        }
    }
}

#[test]
fn text_and_canvas_support_opacity_look_and_follow() {
    let mut tree = window(400, 800);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let scroll = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        sized(FILL, Size::Fixed(200.0)),
    );
    let plain_text = put_text(&mut tree, WINDOW, "plain");
    let faded_text = put_text(&mut tree, WINDOW, "faded");
    let faded_canvas = put_leaf(
        &mut tree,
        WINDOW,
        Content::Canvas(vec![]),
        sized(FILL, Size::Fixed(80.0)),
    );

    // Plain text/canvas stay default without look or follow.
    tree.set_look(
        faded_text,
        Some(Look {
            opacity: 0.4,
            ..Look::default()
        }),
    )
    .unwrap();
    tree.set_look(
        faded_canvas,
        Some(Look {
            opacity: 0.25,
            ..Look::default()
        }),
    )
    .unwrap();
    // Non-opacity look fields and non-opacity follows are refused on leaves.
    assert_eq!(
        tree.set_look(
            faded_text,
            Some(Look {
                fill: Color::Is(0xffff_0000),
                ..Look::default()
            })
        ),
        Err(Refused::OtherPart)
    );
    assert_eq!(
        tree.set_follows(
            faded_text,
            vec![Follow {
                what: Changes::Across,
                along: Along::Scroll(scroll),
                again: false,
                points: vec![[0.0, 0.0], [100.0, 50.0]],
            }]
        ),
        Err(Refused::OtherPart)
    );

    let follow = Follow {
        what: Changes::Opacity,
        along: Along::Scroll(scroll),
        again: false,
        points: vec![[0.0, 1.0], [100.0, 0.0]],
    };
    tree.set_follows(faded_text, vec![follow.clone()]).unwrap();
    tree.set_follows(faded_canvas, vec![follow.clone()])
        .unwrap();

    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&plain_text].look, Look::default());
    assert!(screen.nodes[&plain_text].follows.is_empty());
    assert_eq!(screen.nodes[&faded_text].look.opacity, 0.4);
    assert_eq!(screen.nodes[&faded_canvas].look.opacity, 0.25);
    assert_eq!(screen.nodes[&faded_text].follows, vec![follow.clone()]);
    assert_eq!(screen.nodes[&faded_canvas].follows, vec![follow]);
}

#[test]
fn an_exiting_dragged_part_clears_follow_before_place_and_hears() {
    let mut tree = window(400, 800);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    tree.set_motions(vec![QUICK]);
    let sheet = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        Values {
            size: [Size::Fixed(400.0), Size::Fixed(300.0)],
            ..Values::default()
        },
    );
    tree.set_hears(sheet, hears::DRAG_DOWN | hears::AFTER_SCROLLS)
        .unwrap();
    tree.set_places(
        sheet,
        Some(Rest {
            places: Places::At(vec![0.0, 300.0]),
            at: 0,
            tick: false,
            settle: 0,
        }),
    )
    .unwrap();
    tree.set_follows(
        sheet,
        vec![Follow {
            what: Changes::Down,
            along: Along::FingerDown(sheet),
            again: false,
            points: vec![[-10_000.0, -10_000.0], [10_000.0, 10_000.0]],
        }],
    )
    .unwrap();
    tree.set_ways(
        sheet,
        Ways {
            enter: Way::None,
            exit: Way::Slide,
            motion: 1,
        },
    )
    .unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&sheet].follows.len(), 1);

    tree.goes(sheet).unwrap();
    tree.remove(sheet).unwrap();
    let exit_block = tree.present(ruler).unwrap();
    screen.apply(&exit_block).unwrap();
    // Follow is cleared on exit so the renderer hands off the live drag offset into the exit slide.
    assert!(screen.nodes[&sheet].follows.is_empty());
    assert_eq!(screen.nodes[&sheet].hears, 0);
    assert_eq!(screen.nodes[&sheet].place, [0, 300, 400, 300]);
    // Verify wire order: FOLLOW (19) comes before PLACE (4), which comes before HEARS (12).
    let mut order = Vec::new();
    let mut i = 1;
    while i < exit_block.len() {
        let kind = exit_block[i];
        order.push(kind);
        match kind {
            change::FOLLOW => i += 1 + 4 + 1, // count = 0
            change::PLACE => i += 1 + 4 + 16 + 2,
            change::HEARS => i += 1 + 4 + 2,
            change::SAYS => {
                // id(4) + role(1) + state(1) + label(4+len) + value(4+len)
                i += 1 + 4 + 1 + 1;
                let l1 = u32::from_le_bytes(exit_block[i..i + 4].try_into().unwrap()) as usize;
                i += 4 + l1;
                let l2 = u32::from_le_bytes(exit_block[i..i + 4].try_into().unwrap()) as usize;
                i += 4 + l2;
            }
            other => panic!("unexpected change {other} in exit block"),
        }
    }
    let pos_follow = order.iter().position(|&k| k == change::FOLLOW).unwrap();
    let pos_place = order.iter().position(|&k| k == change::PLACE).unwrap();
    let pos_hears = order.iter().position(|&k| k == change::HEARS).unwrap();
    assert!(
        pos_follow < pos_place && pos_place < pos_hears,
        "order {order:?}"
    );
}

#[test]
fn effects_and_effect_follows_cross_the_wire_and_refuse_damaged_bytes() {
    let mut tree = window(200, 200);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    let scroll = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        Values::default(),
    );
    let card = put(
        &mut tree,
        scroll,
        Kind::Box,
        Values {
            size: [Size::Fixed(100.0), Size::Fixed(100.0)],
            ..Values::default()
        },
    );
    let leaf = tree.add_leaf(Content::Text(Paragraph::default()));
    tree.insert(card, 0, leaf).unwrap();
    assert_eq!(tree.set_effects(WINDOW, vec![]), Err(Refused::OtherPart));
    assert_eq!(tree.set_effects(scroll, vec![]), Err(Refused::OtherPart));
    assert_eq!(tree.set_effects(leaf, vec![]), Err(Refused::OtherPart));

    tree.set_shaders(
        vec!["uniform shader _in; half4 main(float2 p) { return _in.eval(p); }".into()],
        false,
    );
    tree.set_paints(vec![ShaderFill {
        program: 0,
        fallback: Color::None,
        uniforms: vec![],
    }]);
    let grey = [
        0.2126, 0.7152, 0.0722, 0.0, 0.0, 0.2126, 0.7152, 0.0722, 0.0, 0.0, 0.2126, 0.7152, 0.0722,
        0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    let wanted = vec![Effect::Blur(8.0), Effect::Colors(grey), Effect::Shader(0)];
    tree.set_effects(card, wanted.clone()).unwrap();
    let follow = Follow {
        what: Changes::Effect(0),
        along: Along::Scroll(scroll),
        again: false,
        points: vec![[0.0, 0.0], [100.0, 16.0]],
    };
    tree.set_follows(card, vec![follow.clone()]).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(screen.nodes[&card].effects, wanted);
    assert_eq!(screen.nodes[&card].follows, vec![follow]);
    assert!(format!("{screen}").contains("effects=blur(8),colors,shader(0)"));

    // Clearing effects sends an empty list and clears the screen node.
    tree.set_effects(card, vec![]).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(screen.nodes[&card].effects.is_empty());

    // Damaged `effects` blocks are refused.
    let version = super::write::VERSION;
    let mut bad_count = vec![version, change::EFFECTS];
    card.put(&mut bad_count);
    9u8.put(&mut bad_count);
    assert!(screen.apply(&bad_count).is_err());

    let mut bad_blur = vec![version, change::EFFECTS];
    card.put(&mut bad_blur);
    1u8.put(&mut bad_blur);
    0u8.put(&mut bad_blur);
    201.0f32.put(&mut bad_blur);
    assert!(screen.apply(&bad_blur).is_err());

    let mut bad_neg_blur = vec![version, change::EFFECTS];
    card.put(&mut bad_neg_blur);
    1u8.put(&mut bad_neg_blur);
    0u8.put(&mut bad_neg_blur);
    (-1.0f32).put(&mut bad_neg_blur);
    assert!(screen.apply(&bad_neg_blur).is_err());

    let mut bad_kind = vec![version, change::EFFECTS];
    card.put(&mut bad_kind);
    1u8.put(&mut bad_kind);
    3u8.put(&mut bad_kind);
    assert!(screen.apply(&bad_kind).is_err());

    let mut bad_paint = vec![version, change::EFFECTS];
    card.put(&mut bad_paint);
    1u8.put(&mut bad_paint);
    2u8.put(&mut bad_paint);
    5u16.put(&mut bad_paint);
    assert!(screen.apply(&bad_paint).is_err());

    let mut bad_table = vec![version, change::EFFECTS];
    card.put(&mut bad_table);
    1u8.put(&mut bad_table);
    1u8.put(&mut bad_table);
    for _ in 0..20 {
        101.0f32.put(&mut bad_table);
    }
    assert!(screen.apply(&bad_table).is_err());

    // Damaged `follow` value 8 with index >= 8 or unknown value 9 is refused.
    let mut bad_follow_index = vec![version, change::FOLLOW];
    card.put(&mut bad_follow_index);
    1u8.put(&mut bad_follow_index);
    8u8.put(&mut bad_follow_index);
    8u8.put(&mut bad_follow_index);
    0u8.put(&mut bad_follow_index);
    0u32.put(&mut bad_follow_index);
    0u8.put(&mut bad_follow_index);
    1u16.put(&mut bad_follow_index);
    0.0f32.put(&mut bad_follow_index);
    0.0f32.put(&mut bad_follow_index);
    assert!(screen.apply(&bad_follow_index).is_err());

    let mut bad_follow_what = vec![version, change::FOLLOW];
    card.put(&mut bad_follow_what);
    1u8.put(&mut bad_follow_what);
    9u8.put(&mut bad_follow_what);
    0u8.put(&mut bad_follow_what);
    0u32.put(&mut bad_follow_what);
    0u8.put(&mut bad_follow_what);
    1u16.put(&mut bad_follow_what);
    0.0f32.put(&mut bad_follow_what);
    0.0f32.put(&mut bad_follow_what);
    assert!(screen.apply(&bad_follow_what).is_err());
}

#[test]
fn capture_change_and_captured_event_cross_the_wire_and_refuse_damaged_bytes() {
    let mut tree = window(200, 200);
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    // Plain column without a look isn't sent until capture asks for it.
    let group = put(
        &mut tree,
        WINDOW,
        Kind::Column,
        Values {
            size: [Size::Fixed(80.0), Size::Fixed(60.0)],
            ..Values::default()
        },
    );
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(!screen.nodes.contains_key(&group));

    assert_eq!(tree.request_capture(0, group), Err(Refused::OtherPart));
    assert_eq!(tree.request_capture(1, WINDOW), Err(Refused::OtherPart));
    tree.request_capture(7, group).unwrap();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert!(screen.nodes.contains_key(&group));
    assert_eq!(screen.captures, vec![(7, group)]);

    // Damaged change 39 blocks: token 0, window node, missing node.
    let version = super::write::VERSION;
    let mut zero_token = vec![version, change::CAPTURE];
    0u32.put(&mut zero_token);
    group.put(&mut zero_token);
    assert!(screen.apply(&zero_token).is_err());

    let mut window_node = vec![version, change::CAPTURE];
    1u32.put(&mut window_node);
    WINDOW.put(&mut window_node);
    assert!(screen.apply(&window_node).is_err());

    let mut missing_node = vec![version, change::CAPTURE];
    1u32.put(&mut missing_node);
    999u32.put(&mut missing_node);
    assert!(screen.apply(&missing_node).is_err());

    // Event 26 (`captured`) round-trip and damaged bytes.
    let mut good_event = vec![26u8];
    7u32.put(&mut good_event);
    true.put(&mut good_event);
    "/cache/capture.png".to_owned().put(&mut good_event);
    assert_eq!(
        tree.deliver(&good_event).unwrap(),
        Some(Event::Captured {
            token: 7,
            ok: true,
            text: "/cache/capture.png".into(),
        })
    );

    let mut bad_token_event = vec![26u8];
    0u32.put(&mut bad_token_event);
    true.put(&mut bad_token_event);
    "x".to_owned().put(&mut bad_token_event);
    assert!(tree.deliver(&bad_token_event).is_err());

    let mut bad_bool_event = vec![26u8];
    1u32.put(&mut bad_bool_event);
    2u8.put(&mut bad_bool_event);
    "x".to_owned().put(&mut bad_bool_event);
    assert!(tree.deliver(&bad_bool_event).is_err());
}

#[test]
fn least_sizes_text_row_column_and_scroll() {
    let mut tree = Tree::new();
    tree.set_window(400, 800, 1.0, false);
    let mut ruler = Ruler::default();

    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    // Text: longest word ("wonderful" = 9 * 10 = 90).
    let t = put_leaf(
        &mut tree,
        page,
        words("a wonderful day"),
        sized(Size::Least, Size::Fit),
    );
    // Row: sum of children's longest words ("hello" 50 + "worldwide" 90 + gap 10 = 150).
    let row = put(
        &mut tree,
        page,
        Kind::Row,
        Values {
            gap: 10.0,
            size: [Size::Least, Size::Fit],
            ..Values::default()
        },
    );
    let r1 = put_leaf(&mut tree, row, words("hi hello"), Values::default());
    let r2 = put_leaf(
        &mut tree,
        row,
        words("wide worldwide web"),
        Values::default(),
    );
    // Column: max of children's longest words (max(50, 70) + pad 16 = 86).
    let col = put(
        &mut tree,
        page,
        Kind::Column,
        Values {
            pad: [[8.0, 8.0], [0.0, 0.0]],
            size: [Size::Least, Size::Fit],
            ..Values::default()
        },
    );
    let c1 = put_leaf(&mut tree, col, words("one two three"), Values::default());
    let c2 = put_leaf(&mut tree, col, words("a biggest word"), Values::default());
    // Vertical scroll with height: .Least shrinks to its least_height (50), not its content (300).
    let scroll = put(
        &mut tree,
        page,
        Kind::Scroll { across: false },
        Values {
            size: [FILL, Size::Least],
            smallest: [0.0, 50.0],
            ..Values::default()
        },
    );
    put(
        &mut tree,
        scroll,
        Kind::Box,
        sized(FILL, Size::Fixed(300.0)),
    );

    tree.layout(&mut ruler).unwrap();
    assert_eq!(tree.size(t), Some([90, 60])); // 3 lines at 90px
    assert_eq!(tree.size(row), Some([150, 60]));
    assert_eq!(tree.size(r1), Some([50, 40]));
    assert_eq!(tree.size(r2), Some([90, 60]));
    assert_eq!(tree.size(col), Some([86, 100])); // 2 lines + 3 lines
    assert_eq!(tree.size(c1), Some([70, 40]));
    assert_eq!(tree.size(c2), Some([70, 60]));
    assert_eq!(tree.size(scroll), Some([400, 50]));

    // Re-layout after unrelated dirty node asks measure 0 more times (word answers are kept).
    let questions_before = ruler.questions;
    let extra = put(
        &mut tree,
        page,
        Kind::Box,
        sized(Size::Fixed(10.0), Size::Fixed(10.0)),
    );
    tree.layout(&mut ruler).unwrap();
    assert_eq!(tree.size(extra), Some([10, 10]));
    assert_eq!(ruler.questions, questions_before);
}

#[test]
fn least_combines_with_fill_part_and_limits() {
    let mut tree = Tree::new();
    tree.set_window(400, 800, 1.0, false);
    let mut ruler = Ruler::default();

    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    // .Least with .Fill inside: fill child gets its word width, not zero.
    let row_fill = put(&mut tree, page, Kind::Row, sized(Size::Least, Size::Fit));
    let fill_first = put_leaf(
        &mut tree,
        row_fill,
        words("superlongword a"),
        sized(FILL, Size::Fit),
    );
    let fill_second = put_leaf(
        &mut tree,
        row_fill,
        words("b c d e f g h i j"),
        Values::default(),
    );

    // .Least with .Part inside finishes cleanly.
    let row_part = put(&mut tree, page, Kind::Row, sized(Size::Least, Size::Fit));
    let part_first = put_leaf(
        &mut tree,
        row_part,
        words("hello world"),
        sized(Size::Part(0.5), Size::Fit),
    );
    let part_second = put_leaf(&mut tree, row_part, words("ok"), Values::default());

    // .Least clamped by least_width and most_width (least_width wins when they disagree).
    let clamped_least = put_leaf(
        &mut tree,
        page,
        words("hi"),
        Values {
            size: [Size::Least, Size::Fit],
            smallest: [120.0, 0.0],
            ..Values::default()
        },
    );
    let clamped_most = put_leaf(
        &mut tree,
        page,
        words("superlongword"),
        Values {
            size: [Size::Least, Size::Fit],
            largest: [60.0, f32::INFINITY],
            ..Values::default()
        },
    );
    let clamped_both = put_leaf(
        &mut tree,
        page,
        words("hi"),
        Values {
            size: [Size::Least, Size::Fit],
            smallest: [100.0, 0.0],
            largest: [60.0, f32::INFINITY],
            ..Values::default()
        },
    );
    // Row with .Least inside column with .Least, and row capped by most_width.
    let capped_row = put(
        &mut tree,
        page,
        Kind::Row,
        Values {
            size: [Size::Least, Size::Fit],
            largest: [60.0, f32::INFINITY],
            ..Values::default()
        },
    );
    let capped_first = put_leaf(
        &mut tree,
        capped_row,
        words("hello world"),
        Values::default(),
    );
    let capped_second = put_leaf(&mut tree, capped_row, words("foo bar"), Values::default());

    tree.layout(&mut ruler).unwrap();
    assert_eq!(tree.size(row_fill).unwrap()[0], 140);
    assert_eq!(tree.size(fill_first).unwrap()[0], 130);
    assert_eq!(tree.size(fill_second).unwrap()[0], 10);
    assert_eq!(tree.size(row_part).unwrap()[0], 70);
    assert_eq!(tree.size(part_first).unwrap()[0], 35);
    assert_eq!(tree.size(part_second).unwrap()[0], 20);
    assert_eq!(tree.size(clamped_least).unwrap()[0], 120);
    assert_eq!(tree.size(clamped_most).unwrap()[0], 60);
    assert_eq!(tree.size(clamped_both).unwrap()[0], 100);
    assert_eq!(tree.size(capped_row).unwrap()[0], 60);
    assert_eq!(
        tree.size(capped_first).unwrap()[0] + tree.size(capped_second).unwrap()[0],
        60
    );
}

#[test]
fn screen_without_least_never_asks_for_widest_word() {
    struct NoWord(Ruler);
    impl Measure for NoWord {
        fn measure(&mut self, block: &[u8]) -> Vec<u8> {
            for (width, _) in read_questions(block).unwrap() {
                assert_ne!(width, -2, "widest word asked without .Least or Own");
            }
            self.0.measure(block)
        }
    }
    let mut tree = Tree::new();
    tree.set_window(400, 800, 1.0, false);
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    put_leaf(&mut tree, page, words("hello world"), Values::default());
    let mut measure = NoWord(Ruler::default());
    tree.layout(&mut measure).unwrap();
}

#[test]
fn behind_bars_reaches_window_edges_while_normal_keeps_clear() {
    let mut tree = Tree::new();
    tree.set_window(400, 800, 1.0, false);
    tree.set_covered([10, 40, 20, 120]);
    let mut ruler = Ruler::default();

    // Full-page behind_bars reaches (0, 0, 400, 800).
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    let behind = put(&mut tree, page, Kind::Column, sized(FILL, FILL));
    tree.set_behind_bars(behind, true).unwrap();
    let child = put(&mut tree, behind, Kind::Box, sized(FILL, FILL));
    tree.layout(&mut ruler).unwrap();
    assert_eq!(tree.in_window(child), Some([0, 0]));
    assert_eq!(tree.size(child), Some([400, 800]));

    // Stack with behind_bars background and safe-area foreground.
    tree.remove(page).unwrap();
    let second_page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    let stack = put(&mut tree, second_page, Kind::Stack, sized(FILL, FILL));
    let background = put(&mut tree, stack, Kind::Column, sized(FILL, FILL));
    tree.set_behind_bars(background, true).unwrap();
    let background_box = put(&mut tree, background, Kind::Box, sized(FILL, FILL));
    let foreground = put(&mut tree, stack, Kind::Column, sized(FILL, FILL));
    let foreground_box = put(&mut tree, foreground, Kind::Box, sized(FILL, FILL));
    tree.layout(&mut ruler).unwrap();
    assert_eq!(tree.in_window(background_box), Some([0, 0]));
    assert_eq!(tree.size(background_box), Some([400, 800]));
    assert_eq!(tree.in_window(foreground_box), Some([10, 40]));
    assert_eq!(tree.size(foreground_box), Some([370, 640]));

    // LIGHT bit 1 tells the renderer whether any `behind_bars` part is on screen, and clears when gone.
    let mut screen = Screen::new();
    tree.set_light(true);
    let shown = tree.present(&mut ruler).unwrap();
    screen.apply(&shown).unwrap();
    assert_eq!(screen.light, Some(true));
    assert!(screen.behind_bars);

    tree.remove(second_page).unwrap();
    let plain_page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    put(&mut tree, plain_page, Kind::Box, sized(FILL, FILL));
    let gone = tree.present(&mut ruler).unwrap();
    screen.apply(&gone).unwrap();
    assert_eq!(screen.light, Some(true));
    assert!(!screen.behind_bars);

    // Wire validation: light flags > 3 are refused.
    assert!(screen.apply(&[1, change::LIGHT, 4]).is_err());
}

#[test]
fn keyboard_change_emits_keyboard_motion_on_moved_places() {
    fn window_event(width: i32, height: i32, keyboard: i32, less_motion: bool) -> Vec<u8> {
        let mut bytes = vec![9u8];
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend(1.0f32.to_le_bytes());
        bytes.extend(1.0f32.to_le_bytes());
        for edge in [0i32, 40, 0, 20] {
            bytes.extend(edge.to_le_bytes());
        }
        bytes.extend(keyboard.to_le_bytes());
        bytes.push(0);
        bytes.push(u8::from(less_motion));
        bytes.push(0);
        bytes.extend(width.min(height).to_le_bytes());
        bytes
    }

    let mut tree = Tree::new();
    let mut ruler = Ruler::default();
    let mut screen = Screen::new();

    tree.deliver(&window_event(400, 800, 0, false)).unwrap();
    let page = put(&mut tree, WINDOW, Kind::Column, sized(FILL, FILL));
    let top = put(&mut tree, page, Kind::Box, sized(FILL, FILL));
    let bar = put(&mut tree, page, Kind::Box, sized(FILL, Size::Fixed(60.0)));
    tree.set_look(top, Some(Look::default())).unwrap();
    tree.set_look(bar, Some(Look::default())).unwrap();

    // First present: fresh nodes use motion 0.
    let first = tree.present(&mut ruler).unwrap();
    screen.apply(&first).unwrap();
    assert!(screen.keyboard_moved.is_empty());

    // Open keyboard: moved nodes get KEYBOARD_MOTION (65535).
    tree.deliver(&window_event(400, 800, 300, false)).unwrap();
    let open = tree.present(&mut ruler).unwrap();
    screen.apply(&open).unwrap();
    assert!(screen.keyboard_moved.contains(&bar));
    assert_eq!(screen.nodes[&bar].place[1], 800 - 300 - 60);

    // Next frame with no keyboard change does not keep KEYBOARD_MOTION.
    tree.set_values(bar, sized(FILL, Size::Fixed(70.0)))
        .unwrap();
    let plain = tree.present(&mut ruler).unwrap();
    screen.apply(&plain).unwrap();
    assert!(screen.keyboard_moved.is_empty());

    // Close keyboard with less_motion: must use motion 0, not 65535.
    tree.deliver(&window_event(400, 800, 0, true)).unwrap();
    let instant = tree.present(&mut ruler).unwrap();
    screen.apply(&instant).unwrap();
    assert!(screen.keyboard_moved.is_empty());

    // Resize alongside keyboard change: must use motion 0, not 65535.
    tree.deliver(&window_event(800, 400, 200, false)).unwrap();
    let rotated = tree.present(&mut ruler).unwrap();
    screen.apply(&rotated).unwrap();
    assert!(screen.keyboard_moved.is_empty());

    // Wire validation: 65534 in PLACE is refused, and 65535 in LOOK is refused.
    let mut bad_place = vec![1, change::PLACE];
    bar.put(&mut bad_place);
    [0i32, 0, 100, 50].put(&mut bad_place);
    (KEYBOARD_MOTION - 1).put(&mut bad_place);
    assert!(screen.apply(&bad_place).is_err());

    let mut bad_look = vec![1, change::LOOK];
    bar.put(&mut bad_look);
    Look::default().put(&mut bad_look);
    KEYBOARD_MOTION.put(&mut bad_look);
    assert!(screen.apply(&bad_look).is_err());
}

#[test]
fn outline_change_validates_bounds_and_follow_value_seven() {
    let mut tree = window(400, 800);
    let mut ruler = Ruler::default();
    let mut screen = Screen::new();
    let box_node = put(
        &mut tree,
        WINDOW,
        Kind::Box,
        sized(Size::Fixed(100.0), Size::Fixed(100.0)),
    );
    let text_node = put_leaf(&mut tree, box_node, words("Inside"), Values::default());
    let first = vec![
        Step::Move([50.0, 0.0]),
        Step::Line([100.0, 50.0]),
        Step::Line([50.0, 100.0]),
        Step::Line([0.0, 50.0]),
        Step::Close,
    ];
    let second = vec![
        Step::Move([0.0, 0.0]),
        Step::Line([100.0, 0.0]),
        Step::Line([100.0, 100.0]),
        Step::Line([0.0, 100.0]),
        Step::Close,
    ];
    tree.set_outline(
        box_node,
        Some(Outline {
            at: 0.25,
            first: first.clone(),
            second: second.clone(),
        }),
    )
    .unwrap();
    tree.set_follows(
        box_node,
        vec![Follow {
            what: Changes::Outline,
            along: Along::Time(1),
            again: false,
            points: vec![[0.0, 0.0], [200.0, 1.0]],
        }],
    )
    .unwrap();
    let block = tree.present(&mut ruler).unwrap();
    screen.apply(&block).unwrap();
    assert_eq!(
        screen.nodes[&box_node].outline,
        Some(Outline {
            at: 0.25,
            first,
            second,
        })
    );
    assert_eq!(screen.nodes[&box_node].follows.len(), 1);
    assert_eq!(screen.nodes[&box_node].follows[0].what, Changes::Outline);

    // Clearing the outline removes it on the renderer.
    tree.set_outline(box_node, None).unwrap();
    let cleared = tree.present(&mut ruler).unwrap();
    screen.apply(&cleared).unwrap();
    assert_eq!(screen.nodes[&box_node].outline, None);

    // Leaf cannot take an outline or follow value 7.
    assert!(tree.set_outline(text_node, None).is_err());
    assert!(
        tree.set_follows(
            text_node,
            vec![Follow {
                what: Changes::Outline,
                along: Along::Time(1),
                again: false,
                points: vec![[0.0, 0.0], [100.0, 1.0]],
            }]
        )
        .is_err()
    );

    // Wire validation: second path without first is refused.
    let mut bad_second = vec![1, change::OUTLINE];
    box_node.put(&mut bad_second);
    0.5f32.put(&mut bad_second);
    0u32.put(&mut bad_second);
    1u32.put(&mut bad_second);
    Step::Close.put(&mut bad_second);
    assert!(screen.apply(&bad_second).is_err());

    // Wire validation: at > 1.0 is refused.
    let mut bad_at = vec![1, change::OUTLINE];
    box_node.put(&mut bad_at);
    1.5f32.put(&mut bad_at);
    0u32.put(&mut bad_at);
    0u32.put(&mut bad_at);
    assert!(screen.apply(&bad_at).is_err());

    // Wire validation: too many steps (> 50_000) is refused.
    let mut too_many = vec![1, change::OUTLINE];
    box_node.put(&mut too_many);
    0.0f32.put(&mut too_many);
    ((MOST_OUTLINE_STEPS + 1) as u32).put(&mut too_many);
    assert!(screen.apply(&too_many).is_err());

    // Wire validation: a still outline can hold more than 2,000 steps (up to 50,000).
    let still_large = vec![Step::Close; MOST_MOVING_OUTLINE_STEPS + 500];
    let mut still_ok = vec![1, change::OUTLINE];
    box_node.put(&mut still_ok);
    0.0f32.put(&mut still_ok);
    (still_large.len() as u32).put(&mut still_ok);
    for step in &still_large {
        step.put(&mut still_ok);
    }
    0u32.put(&mut still_ok);
    screen.apply(&still_ok).unwrap();
    assert_eq!(
        screen.nodes[&box_node]
            .outline
            .as_ref()
            .unwrap()
            .first
            .len(),
        still_large.len()
    );

    // Wire validation: a moving outline (non-empty second) allows 2,000 steps across both, refuses 2,001.
    let half = MOST_MOVING_OUTLINE_STEPS / 2;
    let mut moving_ok = vec![1, change::OUTLINE];
    box_node.put(&mut moving_ok);
    0.5f32.put(&mut moving_ok);
    (half as u32).put(&mut moving_ok);
    for _ in 0..half {
        Step::Close.put(&mut moving_ok);
    }
    (half as u32).put(&mut moving_ok);
    for _ in 0..half {
        Step::Close.put(&mut moving_ok);
    }
    screen.apply(&moving_ok).unwrap();

    let mut moving_too_many = vec![1, change::OUTLINE];
    box_node.put(&mut moving_too_many);
    0.5f32.put(&mut moving_too_many);
    ((half + 1) as u32).put(&mut moving_too_many);
    for _ in 0..=half {
        Step::Close.put(&mut moving_too_many);
    }
    (half as u32).put(&mut moving_too_many);
    for _ in 0..half {
        Step::Close.put(&mut moving_too_many);
    }
    assert!(screen.apply(&moving_too_many).is_err());

    // Wire validation: outline on window is refused.
    let mut on_window = vec![1, change::OUTLINE];
    WINDOW.put(&mut on_window);
    0.0f32.put(&mut on_window);
    0u32.put(&mut on_window);
    0u32.put(&mut on_window);
    assert!(screen.apply(&on_window).is_err());

    // Wire validation: follow values >= 9 are refused (5/6 are CutTop/CutBottom, 7 is Outline, 8 is Effect).
    for bad_what in [9u8, 10, 255] {
        let mut bad_follow = vec![1, change::FOLLOW];
        box_node.put(&mut bad_follow);
        1u8.put(&mut bad_follow);
        bad_what.put(&mut bad_follow);
        0u8.put(&mut bad_follow); // Time
        1u32.put(&mut bad_follow);
        false.put(&mut bad_follow);
        1u16.put(&mut bad_follow);
        [0.0f32, 0.0f32].put(&mut bad_follow);
        assert!(screen.apply(&bad_follow).is_err());
    }

    // Outline follow (7) and effect follow (8) coexist on the same box.
    tree.set_effects(box_node, vec![Effect::Blur(8.0)]).unwrap();
    tree.set_follows(
        box_node,
        vec![
            Follow {
                what: Changes::Outline,
                along: Along::Time(1),
                again: false,
                points: vec![[0.0, 0.0], [200.0, 1.0]],
            },
            Follow {
                what: Changes::Effect(0),
                along: Along::Time(1),
                again: false,
                points: vec![[0.0, 0.0], [200.0, 12.0]],
            },
        ],
    )
    .unwrap();
    let both = tree.present(&mut ruler).unwrap();
    screen.apply(&both).unwrap();
    assert_eq!(screen.nodes[&box_node].follows.len(), 2);
    assert_eq!(screen.nodes[&box_node].follows[0].what, Changes::Outline);
    assert_eq!(screen.nodes[&box_node].follows[1].what, Changes::Effect(0));
}

#[test]
fn widest_word_joins_styled_pieces_and_splits_at_pictures() {
    let regular = Style::default();
    let bold = Style {
        weight: 700,
        ..Style::default()
    };
    let joined = Paragraph {
        style: regular.clone(),
        align: TextAlign::Start,
        lines: 0,
        selectable: false,
        pieces: vec![
            Piece {
                text: "un".into(),
                style: regular.clone(),
                link: 0,
                picture: None,
            },
            Piece {
                text: "believable".into(),
                style: bold,
                link: 0,
                picture: None,
            },
            Piece {
                text: " ok".into(),
                style: regular.clone(),
                link: 0,
                picture: None,
            },
        ],
    };
    let (word, width) = crate::window::widest_word(&joined);
    assert_eq!(word, "unbelievable");
    let letter = width / 12;
    assert_eq!(width, 12 * letter);

    // Inline picture ends the word before it and does not merge words across it.
    let with_picture = Paragraph {
        style: regular.clone(),
        align: TextAlign::Start,
        lines: 0,
        selectable: false,
        pieces: vec![
            Piece {
                text: "hi".into(),
                style: regular.clone(),
                link: 0,
                picture: None,
            },
            Piece {
                text: String::new(),
                style: regular.clone(),
                link: 0,
                picture: Some(InlinePicture {
                    source: "icon".into(),
                    width: 40.0,
                    height: 20.0,
                    fit: Fit::Fit,
                    tint: Color::None,
                    corners: [0.0; 4],
                }),
            },
            Piece {
                text: "there".into(),
                style: regular.clone(),
                link: 0,
                picture: None,
            },
        ],
    };
    let (pic_word, pic_width) = crate::window::widest_word(&with_picture);
    if 5 * letter > 40 {
        assert_eq!(pic_word, "there");
    }
    assert_eq!(pic_width, (5 * letter).max(40));

    // Layout Ruler (-2) agrees on both joined words and picture boundaries.
    let mut ruler = Ruler::default();
    let mut questions = Vec::new();
    2i32.put(&mut questions);
    (-2i32).put(&mut questions);
    joined.put(&mut questions);
    (-2i32).put(&mut questions);
    with_picture.put(&mut questions);
    let raw = ruler.measure(&questions);
    let joined_w = i32::from_le_bytes(raw[0..4].try_into().unwrap());
    let pic_w = i32::from_le_bytes(raw[16..20].try_into().unwrap());
    assert_eq!(joined_w, 120, "un + believable = 12 * 10");
    assert_eq!(
        pic_w, 50,
        "max(hi=20, pic=40, there=50) = 50, not hithere=70"
    );
}

#[test]
fn scroll_clip_cross_toggles_and_re_emits() {
    let mut tree = Tree::new();
    tree.set_window(300, 200, 1.0, false);
    let box_node = put(&mut tree, WINDOW, Kind::Box, sized(FILL, FILL));
    assert_eq!(
        tree.set_scroll_clip(box_node, false),
        Err(Refused::OtherPart)
    );

    let sc = put(
        &mut tree,
        box_node,
        Kind::Scroll { across: true },
        sized(FILL, Size::Fixed(60.0)),
    );
    put(
        &mut tree,
        sc,
        Kind::Box,
        sized(Size::Fixed(500.0), Size::Fixed(40.0)),
    );

    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((true, true, false, [500, 60]))
    );
    assert!(!format!("{screen}").contains("!clip_cross"));

    tree.set_scroll_clip(sc, false).unwrap();
    let bytes = tree.present(ruler).unwrap();
    assert!(!bytes.is_empty());
    screen.apply(&bytes).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((true, false, false, [500, 60]))
    );
    assert!(format!("{screen}").contains("!clip_cross"));

    // Setting the same value again produces no changes.
    tree.set_scroll_clip(sc, false).unwrap();
    assert!(tree.present(ruler).unwrap().is_empty());

    // Toggling back to true re-emits.
    tree.set_scroll_clip(sc, true).unwrap();
    let bytes = tree.present(ruler).unwrap();
    assert!(!bytes.is_empty());
    screen.apply(&bytes).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((true, true, false, [500, 60]))
    );
}

#[test]
fn scroll_bars_toggles_and_re_emits() {
    let mut tree = Tree::new();
    tree.set_window(300, 200, 1.0, false);
    let box_node = put(&mut tree, WINDOW, Kind::Box, sized(FILL, FILL));
    assert_eq!(
        tree.set_scroll_bars(box_node, true),
        Err(Refused::OtherPart)
    );

    let sc = put(
        &mut tree,
        box_node,
        Kind::Scroll { across: false },
        sized(FILL, FILL),
    );
    put(&mut tree, sc, Kind::Box, sized(FILL, Size::Fixed(400.0)));

    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let mut screen = Screen::new();
    screen.apply(&tree.present(ruler).unwrap()).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((false, true, false, [300, 400]))
    );
    assert!(!format!("{screen}").contains(" bars"));

    tree.set_scroll_bars(sc, true).unwrap();
    let bytes = tree.present(ruler).unwrap();
    assert!(!bytes.is_empty());
    screen.apply(&bytes).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((false, true, true, [300, 400]))
    );
    assert!(format!("{screen}").contains(" bars"));

    // Setting the same value again produces no changes.
    tree.set_scroll_bars(sc, true).unwrap();
    assert!(tree.present(ruler).unwrap().is_empty());

    // Turning it off re-emits.
    tree.set_scroll_bars(sc, false).unwrap();
    let bytes = tree.present(ruler).unwrap();
    assert!(!bytes.is_empty());
    screen.apply(&bytes).unwrap();
    assert_eq!(
        screen.nodes[&sc].scroll,
        Some((false, true, false, [300, 400]))
    );

    // Wire flags are validated: only 0 to 7.
    for bad in [8u8, 9, 255] {
        let mut block = vec![1, change::SCROLL];
        sc.put(&mut block);
        block.push(bad);
        0i32.put(&mut block);
        0i32.put(&mut block);
        assert!(screen.apply(&block).is_err(), "{bad}");
    }
}

#[test]
fn scroll_target_respects_inset_and_clamps() {
    let mut tree = Tree::new();
    tree.set_window(200, 400, 2.0, false); // unit = 2.0
    let sc = put(
        &mut tree,
        WINDOW,
        Kind::Scroll { across: false },
        sized(FILL, FILL),
    );
    put(&mut tree, sc, Kind::Box, sized(FILL, Size::Fixed(1000.0)));
    let ruler = &mut |block: &[u8]| Ruler::default().measure(block);
    let _ = tree.present(ruler).unwrap();
    // Viewport height = 400px, inside = 2000px, max_scroll = 1600px.
    // Target at start=600px, len=100px. inset=32 units -> 64px.
    assert_eq!(tree.scroll_target(sc, 600, 100, 0, 0, 0.0), Some(600));
    assert_eq!(tree.scroll_target(sc, 600, 100, 0, 0, 32.0), Some(536));
    // End: vis_end = 400 - 64 = 336 -> goal = 600 + 100 - 336 = 364.
    assert_eq!(tree.scroll_target(sc, 600, 100, 2, 0, 32.0), Some(364));
    // Center: symmetric inset keeps center at 200 -> goal = 650 - 200 = 450.
    assert_eq!(tree.scroll_target(sc, 600, 100, 1, 0, 32.0), Some(450));
    // Clamping near 0 and max_scroll.
    assert_eq!(tree.scroll_target(sc, 20, 100, 0, 0, 32.0), Some(0));
    assert_eq!(tree.scroll_target(sc, 1920, 80, 2, 0, 32.0), Some(1600));
    // Negative, NaN, and infinite insets fall back to 0.
    assert_eq!(tree.scroll_target(sc, 600, 100, 0, 0, -20.0), Some(600));
    assert_eq!(tree.scroll_target(sc, 600, 100, 0, 0, f64::NAN), Some(600));
    assert_eq!(
        tree.scroll_target(sc, 600, 100, 0, 0, f64::INFINITY),
        Some(600)
    );
}

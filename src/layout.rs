use crate::archive::Archive;
use eframe::egui::{Rect, Vec2, vec2};
use std::collections::{HashMap, HashSet};

pub const CARD: Vec2 = vec2(216., 76.);
// Room between the cards, so lines and families are easy to follow.
const DX: f32 = 256.;
const DY: f32 = 170.;

// Each step includes the nearer groups as well.
pub const SIDE_GROUPS: [&str; 5] = [
    "Syskon",
    "Kusiner",
    "Sysslingar",
    "Fyrmänningar",
    "Femmänningar",
];
const SIDE_CARD: [&str; 5] = ["Syskon", "Kusin", "Syssling", "Fyrmänning", "Femmänning"];

#[derive(Default)]
pub struct Layout {
    pub side_counts: [usize; SIDE_GROUPS.len()],
    pub positions: HashMap<String, Vec2>,
    pub edges: Vec<[Vec2; 2]>,
    /// Edges of families whose children stand far to the side of their
    /// fork. They are drawn faintly so the long lines do not crowd the tree.
    pub faint: HashSet<usize>,
    pub ancestor_junctions: Vec<Vec2>,
    pub family_edges: HashMap<String, std::ops::Range<usize>>,
    pub bounds: Option<Rect>,
    links: HashMap<String, Link>,
    connectors: HashMap<String, Connector>,
    /// Faint lines from a family member who stands on the wrong row for the
    /// family's fork, keyed by family and person, ending at the junction.
    strays: HashMap<(String, String), Vec<[Vec2; 2]>>,
}

/// A step with the arrow keys between cards.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, PartialEq)]
enum Kin {
    Parent,
    Child,
    Sibling,
    Partner,
}
struct Link {
    previous: String,
    family: String,
    kin: Kin,
    label: String,
}
#[derive(Clone, Copy)]
enum Connector {
    Rail(f32),
    /// Junction, the children's rail and how the parents meet.
    Fork(Vec2, f32, Meet),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Meet {
    /// Slanted lines down to the junction (ancestors).
    Slant,
    /// A straight bar below the cards (several partners, lone parents).
    Bar,
    /// A line straight between two cards side by side, with the children's
    /// line from the middle of the gap.
    Side,
}

pub struct Trace<'a> {
    pub people: HashSet<&'a str>,
    pub edges: Vec<[Vec2; 2]>,
    pub families: Vec<(&'a str, std::ops::Range<usize>)>,
}

/// A line from a family member on the wrong row to the family's junction:
/// out of the card into the gap between the rows, sideways to a column that
/// is clear of cards, along it to the junction's height and in to the
/// junction. It keeps off other families' lines (`edges` outside `own`)
/// where it can.
fn stray_path(
    cards: &[Vec2],
    edges: &[[Vec2; 2]],
    own: std::ops::Range<usize>,
    pos: Vec2,
    child: bool,
    junction: Vec2,
) -> [[Vec2; 2]; 4] {
    let port = vec2(0., CARD.y * 0.5);
    let start = if child { pos - port } else { pos + port };
    let away = if child { -1. } else { 1. };
    let outs: Vec<f32> = (0..6).map(|k| start.y + away * (6. + 5. * k as f32)).collect();
    let far_out = outs[outs.len() - 1];
    let (top, bottom) = (far_out.min(junction.y), far_out.max(junction.y));
    let others: Vec<[Vec2; 2]> = edges
        .iter()
        .enumerate()
        .filter(|(i, e)| !own.contains(i) && e[0] != e[1])
        .map(|(_, e)| *e)
        .collect();
    let along = |y: f32, a: f32, b: f32| {
        let (a, b) = (a.min(b), a.max(b));
        others.iter().all(|e| {
            (e[0].y - e[1].y).abs() > 0.5
                || (e[0].y - y).abs() > 2.
                || e[0].x.max(e[1].x) < a + 1.
                || e[0].x.min(e[1].x) > b - 1.
        })
    };
    let down = |x: f32, a: f32, b: f32| {
        let (a, b) = (a.min(b), a.max(b));
        others.iter().all(|e| {
            (e[0].x - e[1].x).abs() > 0.5
                || (e[0].x - x).abs() > 2.
                || e[0].y.max(e[1].y) < a + 1.
                || e[0].y.min(e[1].y) > b - 1.
        })
    };
    let clear = |x: f32| {
        cards.iter().all(|c| {
            (c.x - x).abs() >= CARD.x * 0.5 + 4.
                || c.y + port.y < top
                || c.y - port.y > bottom
        })
    };
    let path = |x: f32, out: f32| {
        let a = vec2(start.x, out);
        let b = vec2(x, out);
        let c = vec2(x, junction.y);
        [[start, a], [a, b], [b, c], [c, junction]]
    };
    // Prefer a column between the member and the junction.
    let toward = if pos.x < junction.x { -1. } else { 1. };
    let columns = (0..400).flat_map(|k| {
        let d = k as f32 * 6.;
        [junction.x + toward * d, junction.x - toward * d]
    });
    let mut fallback = None;
    for x in columns {
        if !clear(x) {
            continue;
        }
        fallback.get_or_insert(x);
        if !along(junction.y, x, junction.x) {
            continue;
        }
        for &out in &outs {
            if along(out, start.x, x) && down(x, out, junction.y) {
                return path(x, out);
            }
        }
    }
    path(fallback.unwrap_or(junction.x), outs[0])
}

impl Layout {
    pub fn relation_label(&self, id: &str) -> &str {
        self.links.get(id).map_or("Fokusperson", |link| &link.label)
    }
    /// The nearest card from `from` in the direction of `step`: the next card
    /// in the same generation, or the card closest in x in the generation
    /// above or below.
    pub fn neighbour(&self, from: &str, step: Step) -> Option<&str> {
        let here = *self.positions.get(from)?;
        let same_row = |p: Vec2| (p.y - here.y).abs() < DY * 0.5;
        let others = self.positions.iter().filter(|(id, _)| id.as_str() != from);
        let (id, _) = match step {
            Step::Left | Step::Right => {
                let sign = if matches!(step, Step::Left) { -1. } else { 1. };
                others
                    .filter(|(_, p)| same_row(**p) && (p.x - here.x) * sign > 0.)
                    .min_by(|a, b| (a.1.x - here.x).abs().total_cmp(&(b.1.x - here.x).abs()))?
            }
            Step::Up | Step::Down => {
                let sign = if matches!(step, Step::Up) { -1. } else { 1. };
                let candidates: Vec<_> = others
                    .filter(|(_, p)| (p.y - here.y) * sign >= DY * 0.5)
                    .collect();
                let row = candidates
                    .iter()
                    .map(|(_, p)| (p.y - here.y).abs())
                    .fold(f32::INFINITY, f32::min);
                candidates
                    .into_iter()
                    .filter(|(_, p)| ((p.y - here.y).abs() - row).abs() < DY * 0.5)
                    .min_by(|a, b| (a.1.x - here.x).abs().total_cmp(&(b.1.x - here.x).abs()))?
            }
        };
        Some(id)
    }
    pub fn is_side_relative(&self, id: &str) -> bool {
        SIDE_CARD.contains(&self.relation_label(id))
    }
    pub fn build(db: &Archive, focus: &str) -> Self {
        Self::with_side_groups(db, focus, 0)
    }
    pub fn with_side_groups(db: &Archive, focus: &str, depth: usize) -> Self {
        Self::with_options(db, focus, true, depth)
    }
    /// The tree around `focus`. Without `siblings` the focus row holds only
    /// the focus person and partners; the menu still counts the siblings.
    pub fn with_options(db: &Archive, focus: &str, siblings: bool, depth: usize) -> Self {
        let depth = if siblings { depth } else { 0 };
        let mut layout = Self::default();
        let root = &db.people[focus];
        layout.positions.insert(focus.to_owned(), Vec2::ZERO);
        let mut families = Vec::new();
        let mut visited_families = HashSet::new();
        // Use the same child order as the descendants row in the parent's view.
        let mut row = Vec::new();
        let mut included = HashSet::new();
        for fid in &root.origins {
            for id in &db.families[fid].children {
                if db.people.contains_key(id) && included.insert(id) {
                    if id != focus {
                        layout.side_counts[0] += 1;
                        if !siblings {
                            continue;
                        }
                        layout.links.insert(
                            id.clone(),
                            Link {
                                previous: focus.into(),
                                family: fid.clone(),
                                kin: Kin::Sibling,
                                label: "Syskon".into(),
                            },
                        );
                    }
                    row.push(id);
                }
            }
        }
        // Children of a parent's other families are half-siblings. They stand
        // left of the full siblings, the father's side first, and hang from
        // the shared parent.
        let mut halves = Vec::new();
        for fid in &root.origins {
            let parents = &db.families[fid].adults;
            let mut sides: Vec<&String> = parents.iter().collect();
            sides.sort_by_key(|id| match db.people.get(*id).and_then(|p| p.sex) {
                Some('M') => 0,
                Some('F') => 2,
                _ => 1,
            });
            for parent in sides {
                let Some(person) = db.people.get(parent) else {
                    continue;
                };
                for other in &person.households {
                    if root.origins.contains(other) || !visited_families.insert(other) {
                        continue;
                    }
                    let family = &db.families[other];
                    // A second record for the same couple holds full siblings.
                    let same_parents = family.adults.len() == parents.len()
                        && family.adults.iter().all(|a| parents.contains(a));
                    let mut any = false;
                    for id in &family.children {
                        if id == focus || !db.people.contains_key(id) || !included.insert(id) {
                            continue;
                        }
                        layout.side_counts[0] += 1;
                        if !siblings {
                            continue;
                        }
                        any = true;
                        layout.links.insert(
                            id.clone(),
                            Link {
                                previous: parent.clone(),
                                family: other.clone(),
                                kin: Kin::Child,
                                label: if same_parents { "Syskon" } else { "Halvsyskon" }.into(),
                            },
                        );
                        halves.push(id);
                    }
                    if any {
                        families.push((other, true));
                    }
                }
            }
        }
        row.splice(0..0, halves);
        if included.insert(&root.id) {
            row.push(&root.id);
        }
        let focus_index = row.iter().position(|id| id.as_str() == focus).unwrap();
        // Partners stand right next to the focus person, before any younger
        // siblings, as couples do in most family tree programs.
        let mut beside = focus_index + 1;
        for fid in &root.households {
            for id in &db.families[fid].adults {
                if db.people.contains_key(id) && included.insert(id) {
                    layout.links.insert(
                        id.clone(),
                        Link {
                            previous: focus.into(),
                            family: fid.clone(),
                            kin: Kin::Partner,
                            label: "Partner".into(),
                        },
                    );
                    row.insert(beside, id);
                    beside += 1;
                }
            }
        }
        for (i, id) in row.into_iter().enumerate() {
            layout
                .positions
                .insert(id.clone(), vec2((i as f32 - focus_index as f32) * DX, 0.));
        }
        for ancestors in [true, false] {
            let mut frontier = vec![focus];
            let mut seen = HashSet::from([focus]);
            for generation in 1.. {
                let mut row = Vec::new();
                let mut next = Vec::new();
                for current in frontier {
                    let person = &db.people[current];
                    let groups = if ancestors {
                        &person.origins
                    } else {
                        &person.households
                    };
                    for fid in groups {
                        if visited_families.insert(fid) {
                            families.push((fid, ancestors));
                        }
                        let f = &db.families[fid];
                        let mut members: Vec<&String> = if ancestors {
                            f.adults.iter().collect()
                        } else {
                            f.children.iter().collect()
                        };
                        if ancestors {
                            // Fathers to the left and mothers to the right,
                            // whatever order the file lists them in.
                            members.sort_by_key(|id| {
                                match db.people.get(*id).and_then(|p| p.sex) {
                                    Some('M') => 0,
                                    Some('F') => 2,
                                    _ => 1,
                                }
                            });
                        }
                        for id in members {
                            if !db.people.contains_key(id) || !seen.insert(id.as_str()) {
                                continue;
                            }
                            next.push(id.as_str());
                            if !layout.positions.contains_key(id) {
                                let mut label = layout
                                    .links
                                    .get(current)
                                    .map_or_else(String::new, |link| link.label.clone());
                                if generation > 1 && generation % 2 == 1 {
                                    label.push(' ');
                                }
                                label.push(match (ancestors, db.people[id].sex) {
                                    (true, Some('M')) => 'f',
                                    (true, Some('F')) => 'm',
                                    (false, Some('M')) => 's',
                                    (false, Some('F')) => 'd',
                                    _ => '?',
                                });
                                layout.links.insert(
                                    id.clone(),
                                    Link {
                                        previous: current.to_owned(),
                                        family: fid.clone(),
                                        label,
                                        kin: if ancestors { Kin::Parent } else { Kin::Child },
                                    },
                                );
                                // Children hang below their own family's line:
                                // just left of the partner when both are shown.
                                let here = layout.positions[current];
                                let anchor = if ancestors {
                                    here.x
                                } else {
                                    let couple: Vec<f32> = f
                                        .adults
                                        .iter()
                                        .filter_map(|a| layout.positions.get(a))
                                        .filter(|p| (p.y - here.y).abs() < 1.)
                                        .map(|p| p.x)
                                        .collect();
                                    if couple.len() > 1 {
                                        couple.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                                            - DX * 0.5
                                    } else {
                                        here.x
                                    }
                                };
                                row.push((id, anchor));
                            }
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                // Relatives from the same branch stay together. Centre the
                // entire generation over the people connecting it to the focus.
                row.sort_by(|a, b| a.1.total_cmp(&b.1));
                // Each family stands centred on the person connecting it:
                // parents above their child, children below their parents.
                // Families that would overlap move apart, as little as
                // possible: pack from the left and from the right and meet
                // halfway, which keeps the order and the spacing.
                let y = generation as f32 * DY * if ancestors { -1. } else { 1. };
                let mut groups: Vec<(f32, usize)> = Vec::new();
                for (_, anchor) in &row {
                    match groups.last_mut() {
                        Some((a, n)) if a == anchor => *n += 1,
                        _ => groups.push((*anchor, 1)),
                    }
                }
                let wanted: Vec<f32> = groups
                    .iter()
                    .map(|&(a, n)| a - (n - 1) as f32 * DX * 0.5)
                    .collect();
                let mut from_left = wanted.clone();
                for i in 1..groups.len() {
                    let free = from_left[i - 1] + groups[i - 1].1 as f32 * DX;
                    from_left[i] = from_left[i].max(free);
                }
                let mut from_right = wanted;
                for i in (0..groups.len().saturating_sub(1)).rev() {
                    let free = from_right[i + 1] - groups[i].1 as f32 * DX;
                    from_right[i] = from_right[i].min(free);
                }
                let mut ids = row.into_iter().map(|(id, _)| id);
                for (i, &(_, n)) in groups.iter().enumerate() {
                    let start = (from_left[i] + from_right[i]) * 0.5;
                    for k in 0..n {
                        let id = ids.next().unwrap();
                        layout
                            .positions
                            .insert(id.clone(), vec2(start + k as f32 * DX, y));
                    }
                }
                frontier = next;
            }
        }
        layout.spread_descendants();
        layout.add_stepchildren(db, root, &mut families, &mut visited_families);
        layout.add_side_branches(db, focus, depth, &mut families, &mut visited_families);
        // Forks are planned first and their rails placed together, so the
        // rails between two rows spread evenly instead of bunching up.
        struct Fork<'a> {
            family: &'a String,
            head: Vec<[Vec2; 2]>,
            junction: Vec2,
            /// The lowest point of the parents' lines, below which rails go.
            floor: f32,
            meet: Meet,
            children: Vec<Vec2>,
            left: f32,
            right: f32,
            child_top: f32,
            rail: f32,
            /// Members on the wrong row: a parent above the other parents or
            /// a child not below them. `true` marks a child.
            strays: Vec<(&'a String, Vec2, bool)>,
        }
        let port = vec2(0., CARD.y * 0.5);
        let mut forks: Vec<Fork> = Vec::new();
        // Bars already drawn below a row, to stack a person's several families.
        let mut bars: Vec<(f32, Vec<f32>)> = Vec::new();
        // The same people can be in several families, for example after a
        // merge. A family whose shown parents and children all are in another
        // family draws no lines of its own and follows that family.
        let members: Vec<(HashSet<&String>, HashSet<&String>)> = families
            .iter()
            .map(|(fid, _)| {
                fn shown<'a>(ids: &'a [String], layout: &Layout) -> HashSet<&'a String> {
                    ids.iter()
                        .filter(|id| layout.positions.contains_key(*id))
                        .collect()
                }
                let f = &db.families[*fid];
                (shown(&f.adults, &layout), shown(&f.children, &layout))
            })
            .collect();
        let mut twins = Vec::new();
        let mut covered = HashSet::new();
        for (i, (adults, children)) in members.iter().enumerate() {
            let size = adults.len() + children.len();
            if let Some(j) = (0..members.len()).find(|&j| {
                let (a, c) = &members[j];
                j != i
                    && !covered.contains(&j)
                    && adults.is_subset(a)
                    && children.is_subset(c)
                    && (a.len() + c.len() > size || j < i)
            }) {
                covered.insert(i);
                twins.push((families[i].0, families[j].0));
            }
        }
        // A lone parent's families share one line down from the parent.
        let mut lone: HashMap<[i32; 2], usize> = HashMap::new();
        for (i, (fid, _)) in families.iter().enumerate() {
            if covered.contains(&i) {
                continue;
            }
            let fid = *fid;
            let f = &db.families[fid];
            fn known<'b>(ids: &'b [String], layout: &Layout) -> Vec<(&'b String, Vec2)> {
                ids.iter()
                    .filter_map(|id| layout.positions.get(id).map(|p| (id, *p)))
                    .collect()
            }
            let parents = known(&f.adults, &layout);
            let children = known(&f.children, &layout);
            if parents.len() + children.len() < 2 {
                continue;
            }
            let lowest_parent = parents
                .iter()
                .map(|p| p.1.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let one_row = parents.iter().all(|p| (p.1.y - lowest_parent).abs() < 1.);
            // The fork joins the parents on the lowest parent row with the
            // children below it. Anyone else in the family, such as a child
            // who also stands among the parents' generation after cousins
            // married, gets a faint line of its own around the cards.
            let mut strays = Vec::new();
            for &(id, p) in &parents {
                if (p.y - lowest_parent).abs() >= 1. {
                    strays.push((id, p, false));
                }
            }
            for &(id, c) in &children {
                if c.y < lowest_parent + 1. {
                    strays.push((id, c, true));
                }
            }
            let ids_children = children;
            let parents: Vec<Vec2> = parents
                .iter()
                .map(|p| p.1)
                .filter(|p| (p.y - lowest_parent).abs() < 1.)
                .collect();
            let children: Vec<Vec2> = ids_children
                .iter()
                .map(|c| c.1)
                .filter(|c| c.y >= lowest_parent + 1.)
                .collect();
            if parents.is_empty() || (children.is_empty() && one_row) {
                // Relatives without a drawn parent above share a plain rail.
                let start = layout.edges.len();
                let everyone: Vec<Vec2> = parents
                    .iter()
                    .copied()
                    .chain(ids_children.iter().map(|c| c.1))
                    .collect();
                let y = parents
                    .first()
                    .map_or_else(|| everyone[0].y - DY * 0.5, |p| p.y + DY * 0.5);
                layout.connectors.insert(fid.clone(), Connector::Rail(y));
                let mut left = f32::INFINITY;
                let mut right = f32::NEG_INFINITY;
                for pos in &everyone {
                    left = left.min(pos.x);
                    right = right.max(pos.x);
                    layout.edges.push([*pos, vec2(pos.x, y)]);
                }
                layout.edges.push([vec2(left, y), vec2(right, y)]);
                layout
                    .family_edges
                    .insert(fid.clone(), start..layout.edges.len());
                continue;
            }
            // From the focus row down, partners side by side share one line
            // between their cards, and other parents meet on a straight bar
            // below them. A person with several partners gets a lower bar
            // for each, so the lines never cross another partner's. Ancestors
            // meet in a V just below the parents, leaving the rest of the gap
            // for the rails.
            let bar = lowest_parent > -1.;
            let key = [parents[0].x as i32, parents[0].y as i32];
            if bar
                && parents.len() == 1
                && strays.is_empty()
                && let Some(&first) = lone.get(&key)
            {
                let fork = &mut forks[first];
                for child in &children {
                    fork.left = fork.left.min(child.x);
                    fork.right = fork.right.max(child.x);
                }
                fork.children.extend(children);
                twins.push((fid, fork.family));
                continue;
            }
            let xs: Vec<f32> = parents.iter().map(|p| p.x).collect();
            let side = bar
                && parents.len() == 2
                && (parents[0].y - parents[1].y).abs() < 1.
                && ((xs[0] - xs[1]).abs() - DX).abs() < 1.;
            let mut head = Vec::new();
            let (junction, meet) = if side {
                let left = xs[0].min(xs[1]);
                let y = parents[0].y;
                head.push([
                    vec2(left + CARD.x * 0.5, y),
                    vec2(left + DX - CARD.x * 0.5, y),
                ]);
                (vec2(left + DX * 0.5, y), Meet::Side)
            } else if bar {
                let level = bars
                    .iter()
                    .filter(|(row, other)| {
                        (row - lowest_parent).abs() < 1. && xs.iter().any(|x| other.contains(x))
                    })
                    .count();
                let right = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let left = xs.iter().copied().fold(f32::INFINITY, f32::min);
                // Bars that would run along each other also step down,
                // such as a couple standing far apart across other bars.
                let crossing = bars
                    .iter()
                    .filter(|(row, other)| {
                        let lo = other.iter().copied().fold(f32::INFINITY, f32::min);
                        let hi = other.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        (row - lowest_parent).abs() < 1.
                            && hi - lo > 1.
                            && right - left > 1.
                            && lo < right
                            && left < hi
                            && !xs.iter().any(|x| other.contains(x))
                    })
                    .count();
                let y = lowest_parent + port.y + 14. + 10. * (level + crossing) as f32;
                // A lone parent who also has a partner's line, such as a
                // partner with stepchildren, gets the line a step to the
                // right so it does not run into the couple's children.
                let x = if xs.len() > 1 {
                    right - DX * 0.5
                } else if level > 0 {
                    right + DX * 0.5
                } else {
                    right
                };
                for parent in &parents {
                    head.push([*parent + port, vec2(parent.x, y)]);
                }
                if xs.len() > 1 || x != right {
                    head.push([vec2(left, y), vec2(x.max(right), y)]);
                }
                bars.push((lowest_parent, xs.clone()));
                (vec2(x, y), Meet::Bar)
            } else {
                let junction = vec2(
                    xs.iter().sum::<f32>() / xs.len() as f32,
                    lowest_parent + port.y + 22.,
                );
                for parent in &parents {
                    head.push([*parent + port, junction]);
                }
                (junction, Meet::Slant)
            };
            let left = children.iter().map(|p| p.x).fold(junction.x, f32::min);
            let right = children.iter().map(|p| p.x).fold(junction.x, f32::max);
            let child_top = children
                .iter()
                .map(|p| p.y - port.y)
                .fold(f32::INFINITY, f32::min);
            if meet == Meet::Bar && parents.len() == 1 && strays.is_empty() {
                lone.insert(key, forks.len());
            }
            forks.push(Fork {
                family: fid,
                head,
                junction,
                floor: junction.y.max(lowest_parent + port.y),
                meet,
                children,
                left,
                right,
                child_top,
                rail: child_top - 10.,
                strays,
            });
        }
        // Rails between the same two rows: families whose rails overlap get
        // separate tracks, and the tracks spread evenly over the free space
        // between the lowest junction and the children.
        let mut gaps: HashMap<i32, Vec<usize>> = HashMap::new();
        for (i, fork) in forks.iter().enumerate() {
            if fork.right - fork.left > 1. {
                gaps.entry(fork.child_top.round() as i32).or_default().push(i);
            }
        }
        for members in gaps.values_mut() {
            members.sort_by(|&a, &b| forks[a].left.total_cmp(&forks[b].left));
            // A parent's line down must end above the rail of another family
            // whose child stands right below that parent, or the two lines
            // run together and the child seems to belong to the wrong parent.
            let over = |j: usize, i: usize| {
                i != j
                    && forks[i]
                        .children
                        .iter()
                        .any(|c| (c.x - forks[j].junction.x).abs() < 1.)
            };
            let mut order = Vec::with_capacity(members.len());
            let mut rest = members.clone();
            while !rest.is_empty() {
                let next = rest
                    .iter()
                    .position(|&i| !rest.iter().any(|&j| over(j, i)))
                    .unwrap_or(0);
                order.push(rest.remove(next));
            }
            let mut lanes: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut track_of: HashMap<usize, usize> = HashMap::new();
            for &i in &order {
                let (l, r) = (forks[i].left, forks[i].right);
                let lowest = members
                    .iter()
                    .filter(|&&j| over(j, i))
                    .filter_map(|j| track_of.get(j))
                    .map(|&t| t + 1)
                    .max()
                    .unwrap_or(0);
                let track = (lowest..)
                    .find(|&t| {
                        lanes.get(t).is_none_or(|lane| {
                            lane.iter().all(|&(a, b)| b + 24. < l || r + 24. < a)
                        })
                    })
                    .unwrap();
                if lanes.len() <= track {
                    lanes.resize(track + 1, Vec::new());
                }
                lanes[track].push((l, r));
                track_of.insert(i, track);
            }
            let tracks: Vec<usize> = members.iter().map(|i| track_of[i]).collect();
            let track_ends = lanes;
            let top = members
                .iter()
                .map(|&i| forks[i].floor)
                .fold(f32::NEG_INFINITY, f32::max)
                + 6.;
            let bottom = forks[members[0]].child_top - 8.;
            let step = (bottom - top) / (track_ends.len() + 1) as f32;
            for (&i, &track) in members.iter().zip(&tracks) {
                forks[i].rail = top + step * (track + 1) as f32;
            }
        }
        let cards: Vec<Vec2> = layout.positions.values().copied().collect();
        let mut pending = Vec::new();
        for fork in forks {
            let start = layout.edges.len();
            let y = if fork.children.is_empty() {
                fork.junction.y
            } else {
                fork.rail
            };
            layout.edges.extend(fork.head);
            // Lines for members on the wrong row are routed once all other
            // lines are known; keep their place in the family's edges.
            for (id, pos, child) in &fork.strays {
                pending.push((layout.edges.len(), fork.family, *id, *pos, *child, fork.junction));
                for _ in 0..4 {
                    layout.faint.insert(layout.edges.len());
                    layout.edges.push([fork.junction, fork.junction]);
                }
            }
            if fork.children.is_empty() {
                layout.connectors.insert(
                    fork.family.clone(),
                    Connector::Fork(fork.junction, y, fork.meet),
                );
                layout
                    .family_edges
                    .insert(fork.family.clone(), start..layout.edges.len());
                continue;
            }
            // A family whose nearest child stands more than two cards from
            // its fork gets a faint line down and across. The focus person's
            // own and parents' families always stay clear.
            let detour = fork
                .children
                .iter()
                .map(|c| (c.x - fork.junction.x).abs())
                .fold(f32::INFINITY, f32::min);
            let far = detour > 2. * DX && fork.junction.y < -DY;
            if far {
                layout.faint.insert(layout.edges.len());
            }
            layout.edges.push([fork.junction, vec2(fork.junction.x, y)]);
            if fork.right - fork.left > 1. {
                if far {
                    layout.faint.insert(layout.edges.len());
                }
                layout
                    .edges
                    .push([vec2(fork.left, y), vec2(fork.right, y)]);
            }
            for child in &fork.children {
                layout.edges.push([vec2(child.x, y), *child - port]);
            }
            layout.ancestor_junctions.push(fork.junction);
            layout.connectors.insert(
                fork.family.clone(),
                Connector::Fork(fork.junction, y, fork.meet),
            );
            layout
                .family_edges
                .insert(fork.family.clone(), start..layout.edges.len());
        }
        for (at, family, id, pos, child, junction) in pending {
            let own = layout.family_edges[family].clone();
            let path = stray_path(&cards, &layout.edges, own, pos, child, junction);
            layout.edges[at..at + 4].copy_from_slice(&path);
            layout
                .strays
                .insert((family.clone(), id.clone()), path.to_vec());
        }
        // A family can borrow from one that itself borrows, so follow the
        // chain until a family with its own line.
        let borrowed: HashMap<&String, &String> = twins.into_iter().collect();
        for &fid in borrowed.keys() {
            let mut other = borrowed[fid];
            for _ in 0..borrowed.len() {
                match borrowed.get(other) {
                    Some(&next) => other = next,
                    None => break,
                }
            }
            if let Some(&connector) = layout.connectors.get(other) {
                layout.connectors.insert(fid.clone(), connector);
            }
        }
        let mut bounds = Rect::NOTHING;
        for pos in layout.positions.values() {
            bounds = bounds.union(Rect::from_center_size(pos.to_pos2(), CARD));
        }
        for edge in &layout.edges {
            for p in edge {
                bounds.extend_with(p.to_pos2());
            }
        }
        layout.bounds = Some(bounds);
        layout
    }
    /// Packs the descendants as a tidy tree: every family's children stand
    /// right below their parent, and each branch moves as close to the one
    /// before as their cards allow row by row, so no family's line has to
    /// pass another family's.
    fn spread_descendants(&mut self) {
        let mut kids: HashMap<&str, Vec<(f32, &str)>> = HashMap::new();
        let mut first_row = Vec::new();
        for (id, link) in &self.links {
            let Some(pos) = self.positions.get(id) else {
                continue;
            };
            if link.kin != Kin::Child || pos.y < 1. {
                continue;
            }
            if pos.y < DY + 1. {
                first_row.push((pos.x, id.as_str()));
            } else {
                kids.entry(link.previous.as_str())
                    .or_default()
                    .push((pos.x, id.as_str()));
            }
        }
        if first_row.is_empty() {
            return;
        }
        for list in kids.values_mut() {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        first_row.sort_by(|a, b| a.0.total_cmp(&b.0));
        type Contour = Vec<(f32, f32)>;
        /// Places a row of branches next to each other. Returns each
        /// branch's x and the row's contour, both relative to the first.
        fn row<'a>(
            ids: &[&'a str],
            kids: &HashMap<&'a str, Vec<(f32, &'a str)>>,
            rel: &mut HashMap<&'a str, f32>,
        ) -> (Vec<f32>, Contour) {
            let mut xs = Vec::new();
            let mut merged: Contour = Vec::new();
            for &id in ids {
                let contour = branch(id, kids, rel);
                let x = merged
                    .iter()
                    .zip(&contour)
                    .map(|(m, c)| m.1 - c.0 + DX)
                    .fold(f32::NEG_INFINITY, f32::max);
                let x = if merged.is_empty() { 0. } else { x };
                for (depth, c) in contour.iter().enumerate() {
                    let c = (c.0 + x, c.1 + x);
                    match merged.get_mut(depth) {
                        Some(m) => *m = (m.0.min(c.0), m.1.max(c.1)),
                        None => merged.push(c),
                    }
                }
                xs.push(x);
            }
            (xs, merged)
        }
        /// Lays out a person's branch with the person at 0 and returns its
        /// contour: the leftmost and rightmost card centre in each row.
        fn branch<'a>(
            id: &'a str,
            kids: &HashMap<&'a str, Vec<(f32, &'a str)>>,
            rel: &mut HashMap<&'a str, f32>,
        ) -> Contour {
            let list: Vec<&str> = kids
                .get(id)
                .map(|l| l.iter().map(|&(_, k)| k).collect())
                .unwrap_or_default();
            let mut contour = vec![(0., 0.)];
            if list.is_empty() {
                return contour;
            }
            let (xs, below) = row(&list, kids, rel);
            let centre = (xs[0] + xs[xs.len() - 1]) * 0.5;
            for (&kid, x) in list.iter().zip(xs) {
                rel.insert(kid, x - centre);
            }
            contour.extend(below.into_iter().map(|(l, r)| (l - centre, r - centre)));
            contour
        }
        fn settle<'a>(
            id: &'a str,
            at: Vec2,
            kids: &HashMap<&'a str, Vec<(f32, &'a str)>>,
            rel: &HashMap<&'a str, f32>,
            out: &mut HashMap<String, Vec2>,
        ) {
            out.insert(id.to_owned(), at);
            for &(_, kid) in kids.get(id).map_or(&[][..], |l| l.as_slice()) {
                settle(kid, vec2(at.x + rel[kid], at.y + DY), kids, rel, out);
            }
        }
        // The children's row is centred where it stood before, below the
        // focus person's families.
        let ids: Vec<&str> = first_row.iter().map(|&(_, id)| id).collect();
        let before = (first_row[0].0 + first_row[first_row.len() - 1].0) * 0.5;
        let mut rel = HashMap::new();
        let (xs, _) = row(&ids, &kids, &mut rel);
        let shift = before - (xs[0] + xs[xs.len() - 1]) * 0.5;
        let mut out = HashMap::new();
        for (&id, x) in ids.iter().zip(xs) {
            settle(id, vec2(x + shift, DY), &kids, &rel, &mut out);
        }
        self.positions.extend(out);
    }
    /// A partner's children from other families stand to the right in the
    /// children's row and hang from the partner.
    fn add_stepchildren<'a>(
        &mut self,
        db: &'a Archive,
        root: &'a crate::archive::Person,
        families: &mut Vec<(&'a String, bool)>,
        visited: &mut HashSet<&'a String>,
    ) {
        let mut right = self
            .positions
            .values()
            .filter(|p| (p.y - DY).abs() < 1.)
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max);
        for fid in &root.households {
            for partner in &db.families[fid].adults {
                let (Some(person), Some(at)) =
                    (db.people.get(partner), self.positions.get(partner))
                else {
                    continue;
                };
                let at = at.x;
                if partner == &root.id {
                    continue;
                }
                for other in &person.households {
                    let family = &db.families[other];
                    if root.households.contains(other)
                        || family.adults.contains(&root.id)
                        || visited.contains(other)
                    {
                        continue;
                    }
                    let mut any = false;
                    for id in &family.children {
                        if !db.people.contains_key(id) || self.positions.contains_key(id) {
                            continue;
                        }
                        // Start below the partner's line, half a step to the right.
                        let x = if right.is_finite() {
                            (right + DX).max(at + DX * 0.5)
                        } else {
                            at + DX * 0.5
                        };
                        right = x;
                        self.positions.insert(id.clone(), vec2(x, DY));
                        self.links.insert(
                            id.clone(),
                            Link {
                                previous: partner.clone(),
                                family: other.clone(),
                                kin: Kin::Child,
                                label: "Styvbarn".into(),
                            },
                        );
                        any = true;
                    }
                    if any {
                        visited.insert(other);
                        families.push((other, false));
                    }
                }
            }
        }
    }
    fn add_side_branches<'a>(
        &mut self,
        db: &'a Archive,
        focus: &'a str,
        depth: usize,
        families: &mut Vec<(&'a String, bool)>,
        visited: &mut HashSet<&'a String>,
    ) {
        // Keep the existing tree anchored and allocate new cards outside each row.
        let mut spans = HashMap::new();
        for pos in self.positions.values() {
            let span = spans.entry((pos.y / DY) as i32).or_insert((pos.x, pos.x));
            span.0 = span.0.min(pos.x);
            span.1 = span.1.max(pos.x);
        }
        let mut ancestors = vec![focus];
        let mut seen_ancestors = HashSet::from([focus]);
        // Track the undisplayed branches as well to count each menu group.
        let mut hidden = HashSet::new();
        for degree in 1..SIDE_CARD.len() {
            let mut parents = Vec::new();
            for ancestor in ancestors {
                for fid in &db.people[ancestor].origins {
                    for id in &db.families[fid].adults {
                        if db.people.contains_key(id) && seen_ancestors.insert(id.as_str()) {
                            parents.push(id.as_str());
                        }
                    }
                }
            }
            for &ancestor in &parents {
                // Follow a sibling of this ancestor down exactly as many
                // generations as we went up. Keep only paths reaching that row.
                let mut layers = Vec::new();
                let mut frontier = vec![ancestor];
                let mut discovered = HashSet::from([ancestor]);
                for step in 0..=degree {
                    let mut layer = Vec::new();
                    for from in frontier {
                        let p = &db.people[from];
                        let groups = if step == 0 { &p.origins } else { &p.households };
                        for fid in groups {
                            for child in &db.families[fid].children {
                                let id = child.as_str();
                                if !db.people.contains_key(id) || !discovered.insert(id) {
                                    continue;
                                }
                                // A previously drawn branch has a closer relationship.
                                if self.positions.contains_key(id) || hidden.contains(id) {
                                    continue;
                                }
                                layer.push((from, fid, id));
                            }
                        }
                    }
                    frontier = layer.iter().map(|&(_, _, id)| id).collect();
                    layers.push(layer);
                    if frontier.is_empty() {
                        break;
                    }
                }
                if frontier.is_empty() {
                    continue;
                }
                self.side_counts[degree] += frontier.len();
                let mut needed: HashSet<_> = frontier.into_iter().collect();
                for layer in layers.iter_mut().rev() {
                    layer.retain(|&(_, _, id)| needed.contains(id));
                    needed = layer.iter().map(|&(from, _, _)| from).collect();
                }
                if degree > depth {
                    hidden.extend(layers.iter().flatten().map(|&(_, _, id)| id));
                    continue;
                }
                let left = self.positions[ancestor].x < 0.;
                for (step, layer) in layers.into_iter().enumerate() {
                    let row = step as i32 - degree as i32;
                    let span = spans.entry(row).or_insert((0., 0.));
                    for (from, fid, id) in layer {
                        let x = if left {
                            span.0 -= DX;
                            span.0
                        } else {
                            span.1 += DX;
                            span.1
                        };
                        self.positions
                            .insert(id.to_owned(), vec2(x, row as f32 * DY));
                        let label = if row == 0 {
                            SIDE_CARD[degree]
                        } else {
                            "Sidogren"
                        };
                        self.links.insert(
                            id.to_owned(),
                            Link {
                                previous: from.to_owned(),
                                family: fid.clone(),
                                kin: if step == 0 { Kin::Sibling } else { Kin::Child },
                                label: label.to_owned(),
                            },
                        );
                        if visited.insert(fid) {
                            families.push((fid, true));
                        }
                    }
                }
            }
            ancestors = parents;
        }
    }
    pub fn trace<'a>(&'a self, mut id: &'a str) -> Trace<'a> {
        let mut people = HashSet::from([id]);
        let mut families = Vec::new();
        let mut edges = Vec::new();
        let port = vec2(0., CARD.y * 0.5);
        while let Some(link) = self.links.get(id) {
            let next = link.previous.as_str();
            let a = self.positions[id];
            let b = self.positions[next];
            let start = edges.len();
            match self.connectors[&link.family] {
                Connector::Rail(y) => {
                    let rail_a = vec2(a.x, y);
                    let rail_b = vec2(b.x, y);
                    edges.extend([[a, rail_a], [rail_a, rail_b], [rail_b, b]]);
                }
                Connector::Fork(junction, y, meet)
                    if self.strays.contains_key(&(link.family.clone(), id.to_owned()))
                        || self.strays.contains_key(&(link.family.clone(), next.to_owned())) =>
                {
                    // Someone on the wrong row: each side's own way to the
                    // junction.
                    let side = vec2(CARD.x * 0.5, 0.);
                    let way = |person: &str, pos: Vec2, child: bool| {
                        if let Some(path) =
                            self.strays.get(&(link.family.clone(), person.to_owned()))
                        {
                            return path.clone();
                        }
                        if child {
                            let c = vec2(pos.x, y);
                            let j = vec2(junction.x, y);
                            return vec![[pos - port, c], [c, j], [j, junction]];
                        }
                        match meet {
                            Meet::Side => {
                                let edge = if pos.x < junction.x {
                                    pos + side
                                } else {
                                    pos - side
                                };
                                vec![[edge, junction]]
                            }
                            Meet::Bar => {
                                let down = vec2(pos.x, junction.y);
                                vec![[pos + port, down], [down, junction]]
                            }
                            Meet::Slant => vec![[pos + port, junction]],
                        }
                    };
                    let (a_child, b_child) = match link.kin {
                        Kin::Partner => (false, false),
                        Kin::Sibling => (true, true),
                        Kin::Parent => (false, true),
                        Kin::Child => (true, false),
                    };
                    edges.extend(way(id, a, a_child));
                    edges.extend(way(next, b, b_child));
                }
                Connector::Fork(junction, y, meet) => {
                    let side = vec2(CARD.x * 0.5, 0.);
                    // In this direction a is the parent and b is the child,
                    // except for a sibling hop where both use the child rail.
                    if link.kin == Kin::Partner && meet == Meet::Side {
                        let (l, r) = if a.x < b.x { (a, b) } else { (b, a) };
                        edges.push([l + side, r - side]);
                    } else if link.kin == Kin::Partner && meet == Meet::Bar {
                        let (ra, rb) = (vec2(a.x, junction.y), vec2(b.x, junction.y));
                        edges.extend([[a + port, ra], [ra, rb], [rb, b + port]]);
                    } else if link.kin == Kin::Partner {
                        edges.extend([[a + port, junction], [junction, b + port]]);
                    } else if link.kin == Kin::Sibling {
                        let ra = vec2(a.x, y);
                        let rb = vec2(b.x, y);
                        edges.extend([[a - port, ra], [ra, rb], [rb, b - port]]);
                    } else {
                        let (parent, child) = if link.kin == Kin::Parent {
                            (a, b)
                        } else {
                            (b, a)
                        };
                        if meet == Meet::Side {
                            let edge = if parent.x < junction.x {
                                parent + side
                            } else {
                                parent - side
                            };
                            edges.push([edge, junction]);
                        } else if meet == Meet::Bar {
                            let down = vec2(parent.x, junction.y);
                            edges.extend([[parent + port, down], [down, junction]]);
                        } else {
                            edges.push([parent + port, junction]);
                        }

                        let j = vec2(junction.x, y);
                        let c = vec2(child.x, y);
                        edges.extend([[junction, j], [j, c], [c, child - port]]);
                    }
                }
            }
            families.push((link.family.as_str(), start..edges.len()));
            people.insert(next);
            id = next;
        }
        Trace {
            people,
            edges,
            families,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_groups_expand_by_degree_and_only_draw_connecting_branches() {
        let mut ged = String::new();
        // One chain of direct ancestors. Each has one sibling with a
        // descending line reaching the focus generation and one without children.
        for n in 0..=4 {
            ged.push_str(&format!("0 @A{n}@ INDI\n1 FAMC @F{n}@\n"));
            if n > 0 {
                ged.push_str(&format!("1 FAMS @F{}@\n", n - 1));
            }
            for k in 0..=n {
                ged.push_str(&format!("0 @C{n}-{k}@ INDI\n"));
                if k == 0 {
                    ged.push_str(&format!("1 FAMC @F{n}@\n"));
                } else {
                    ged.push_str(&format!("1 FAMC @B{n}-{}@\n", k - 1));
                }
                if k < n {
                    ged.push_str(&format!("1 FAMS @B{n}-{k}@\n"));
                }
            }
            ged.push_str(&format!("0 @Leaf{n}@ INDI\n1 FAMC @F{n}@\n"));
        }
        let db = crate::archive::parse(&ged).unwrap();
        for depth in 0..=4 {
            let view = Layout::with_side_groups(&db, "@A0@", depth);
            assert_eq!(view.side_counts, [2, 1, 1, 1, 1]);
            for (degree, label) in SIDE_CARD.iter().enumerate() {
                let id = format!("@C{degree}-{degree}@");
                assert_eq!(view.positions.contains_key(&id), degree <= depth);
                if degree <= depth {
                    assert_eq!(view.relation_label(&id), *label);
                    assert_eq!(view.positions[&id].y, 0.);
                    assert!(view.trace(&id).people.contains("@A0@"));
                }
                if degree > 0 {
                    assert!(!view.positions.contains_key(&format!("@Leaf{degree}@")));
                }
            }
        }
    }

    #[test]
    fn siblings_keep_their_offsets_when_each_child_is_selected() {
        let db=crate::archive::parse("0 @P@ INDI\n1 FAMS @F@\n0 @A@ INDI\n1 FAMC @F@\n0 @B@ INDI\n1 FAMC @F@\n0 @C@ INDI\n1 FAMC @F@").unwrap();
        let parent = Layout::build(&db, "@P@");
        for child in ["@A@", "@B@", "@C@"] {
            let view = Layout::build(&db, child);
            for sibling in ["@A@", "@B@", "@C@"] {
                assert_eq!(
                    view.positions[sibling].x,
                    parent.positions[sibling].x - parent.positions[child].x
                );
            }
        }
    }
    #[test]
    fn fathers_stand_left_of_mothers_whatever_the_file_order() {
        let db = crate::archive::parse("0 @C@ INDI\n1 FAMC @F@\n0 @M@ INDI\n1 SEX F\n1 FAMS @F@\n0 @P@ INDI\n1 SEX M\n1 FAMS @F@\n0 @F@ FAM\n1 WIFE @M@\n1 HUSB @P@\n1 CHIL @C@").unwrap();
        let layout = Layout::build(&db, "@C@");
        assert!(layout.positions["@P@"].x < layout.positions["@M@"].x);
    }
    #[test]
    fn arrow_keys_step_to_the_nearest_card() {
        let mut layout = Layout::default();
        for (id, x, y) in [
            ("focus", 0., 0.),
            ("sibling", DX, 0.),
            ("far", 3. * DX, 0.),
            ("father", -DX * 0.5, -DY),
            ("mother", DX * 0.5, -DY),
            ("grandfather", -DX * 2., -2. * DY),
            ("child", DX * 0.4, DY),
        ] {
            layout.positions.insert(id.into(), vec2(x, y));
        }
        assert_eq!(layout.neighbour("focus", Step::Right), Some("sibling"));
        assert_eq!(layout.neighbour("sibling", Step::Right), Some("far"));
        assert_eq!(layout.neighbour("focus", Step::Left), None);
        // Up chooses the nearest generation, not the nearest card overall.
        assert_eq!(layout.neighbour("sibling", Step::Up), Some("mother"));
        assert_eq!(layout.neighbour("father", Step::Up), Some("grandfather"));
        assert_eq!(layout.neighbour("focus", Step::Down), Some("child"));
        assert_eq!(layout.neighbour("child", Step::Down), None);
        assert_eq!(layout.neighbour("missing", Step::Up), None);
    }
    #[test]
    fn siblings_share_one_rail_with_vertical_drops() {
        let db=crate::archive::parse("0 @P@ INDI\n1 FAMS @F@\n0 @Q@ INDI\n1 FAMS @F@\n0 @A@ INDI\n1 FAMC @F@\n0 @B@ INDI\n1 FAMC @F@\n0 @C@ INDI\n1 FAMC @F@").unwrap();
        let layout = Layout::build(&db, "@B@");
        let edges = &layout.edges[layout.family_edges["@F@"].clone()];
        let rails: Vec<_> = edges
            .iter()
            .filter(|[a, b]| a.y == b.y && a.x != b.x)
            .collect();
        assert_eq!(rails.len(), 1);
        let [left, right] = *rails[0];
        for id in ["@A@", "@B@", "@C@"] {
            let top = layout.positions[id] - vec2(0., CARD.y * 0.5);
            assert!(left.x <= top.x && top.x <= right.x && left.y < top.y);
            assert!(edges.contains(&[vec2(top.x, left.y), top]));
        }
    }
    #[test]
    fn each_ancestor_family_has_its_own_fork() {
        let db=crate::archive::parse("0 @F@ INDI\n1 FAMC @A@\n0 @L@ INDI\n1 FAMS @A@\n1 FAMC @B@\n0 @R@ INDI\n1 FAMS @A@\n1 FAMC @C@\n0 @LL@ INDI\n1 FAMS @B@\n0 @LR@ INDI\n1 FAMS @B@\n0 @RL@ INDI\n1 FAMS @C@\n0 @RR@ INDI\n1 FAMS @C@").unwrap();
        let layout = Layout::build(&db, "@F@");
        let port = vec2(0., CARD.y / 2.);
        let mut forks = Vec::new();
        for (family, child, parents) in [
            ("@B@", "@L@", ["@LL@", "@LR@"]),
            ("@C@", "@R@", ["@RL@", "@RR@"]),
        ] {
            let edges = &layout.edges[layout.family_edges[family].clone()];
            let fork = edges[0][1];
            assert_eq!(edges.len(), 5);
            for parent in parents {
                assert!(edges.contains(&[layout.positions[parent] + port, fork]));
            }
            let drop = &edges[2..];
            assert_eq!(drop[0][0], fork);
            assert_eq!(drop[0][1].y, drop[1][0].y);
            assert_eq!(drop[1][1].y, drop[2][0].y);
            assert_eq!(drop[2][1], layout.positions[child] - port);
            assert!(drop.iter().all(|[a, b]| a.x == b.x || a.y == b.y));
            assert_ne!(fork.x, layout.positions[child].x);
            let trace = layout.trace(parents[0]);
            assert!(trace.edges.contains(&drop[0]) && trace.edges.contains(&drop[2]));
            assert!(
                trace.edges.contains(&drop[1]) || trace.edges.contains(&[drop[1][1], drop[1][0]])
            );
            forks.push(fork);
        }
        assert_ne!(forks[0], forks[1]);
    }
    #[test]
    fn includes_close_family_without_expanding_collateral_branches() {
        let db=crate::archive::parse("0 @P@ INDI\n1 FAMC @A@\n1 FAMS @B@\n0 @Sibling@ INDI\n1 FAMC @A@\n1 FAMS @C@\n0 @Niece@ INDI\n1 FAMC @C@\n0 @Partner@ INDI\n1 FAMS @B@\n1 FAMC @D@\n0 @Inlaw@ INDI\n1 FAMS @D@").unwrap();
        let layout = Layout::build(&db, "@P@");
        assert_eq!(layout.positions.len(), 3);
        assert!(layout.positions.contains_key("@Sibling@"));
        assert!(layout.positions.contains_key("@Partner@"));
        assert!(!layout.family_edges.contains_key("@C@"));
        let sibling = Layout::build(&db, "@Sibling@");
        assert!(sibling.positions.contains_key("@Niece@"));
        assert!(!sibling.positions.contains_key("@Partner@"));
    }
}

#[cfg(test)]
mod couple_tests {
    use super::*;

    fn big_family() -> Archive {
        crate::archive::parse(
            "0 @Old@ INDI\n1 FAMC @P@\n0 @Me@ INDI\n1 SEX M\n1 FAMC @P@\n1 FAMS @F@
0 @Young1@ INDI\n1 FAMC @P@\n0 @Young2@ INDI\n1 FAMC @P@\n0 @Wife@ INDI\n1 SEX F\n1 FAMS @F@
0 @Kid@ INDI\n1 FAMC @F@\n0 @Dad@ INDI\n1 SEX M\n1 FAMS @P@
0 @P@ FAM\n1 HUSB @Dad@\n1 CHIL @Old@\n1 CHIL @Me@\n1 CHIL @Young1@\n1 CHIL @Young2@
0 @F@ FAM\n1 HUSB @Me@\n1 WIFE @Wife@\n1 CHIL @Kid@",
        )
        .unwrap()
    }

    #[test]
    fn the_partner_stands_next_to_the_focus_before_younger_siblings() {
        let layout = Layout::build(&big_family(), "@Me@");
        let x = |id: &str| layout.positions[id].x;
        assert_eq!(x("@Old@"), -DX);
        assert_eq!(x("@Wife@"), DX);
        assert!(x("@Young1@") > x("@Wife@") && x("@Young2@") > x("@Young1@"));
        // The couple's children hang from a fork between the parents.
        let Some(Connector::Fork(junction, _, Meet::Side)) = layout.connectors.get("@F@") else {
            panic!("ingen gaffel för familjen");
        };
        assert_eq!(junction.x, (x("@Me@") + x("@Wife@")) / 2.);
        let trace = layout.trace("@Kid@");
        assert!(trace.people.contains("@Me@"));
    }

    #[test]
    fn a_couples_second_childless_family_draws_no_extra_line() {
        let db = crate::archive::parse(
            "0 @Me@ INDI\n1 FAMS @Copy@\n1 FAMS @F@\n0 @Wife@ INDI\n1 FAMS @Copy@\n1 FAMS @F@\n\
             0 @Kid@ INDI\n1 FAMC @F@\n\
             0 @F@ FAM\n1 HUSB @Me@\n1 WIFE @Wife@\n1 CHIL @Kid@\n\
             0 @Copy@ FAM\n1 HUSB @Me@\n1 WIFE @Wife@\n",
        )
        .unwrap();
        let layout = Layout::build(&db, "@Me@");
        assert!(layout.family_edges.contains_key("@F@"));
        assert!(!layout.family_edges.contains_key("@Copy@"));
        assert!(layout.trace("@Wife@").people.contains("@Me@"));
        assert!(layout.trace("@Kid@").people.contains("@Me@"));
    }

    #[test]
    fn a_partner_on_another_row_gets_a_line_around_the_cards() {
        // My son married his brother's daughter, who stands a row below
        // him under her father.
        let db = crate::archive::parse(
            "0 @Me@ INDI\n1 FAMS @F1@\n\
             0 @Son@ INDI\n1 FAMC @F1@\n1 FAMS @F3@\n\
             0 @Sib@ INDI\n1 FAMC @F1@\n1 FAMS @F2@\n\
             0 @Niece@ INDI\n1 FAMC @F2@\n1 FAMS @F3@\n\
             0 @F1@ FAM\n1 HUSB @Me@\n1 CHIL @Son@\n1 CHIL @Sib@\n\
             0 @F2@ FAM\n1 HUSB @Sib@\n1 CHIL @Niece@\n\
             0 @F3@ FAM\n1 HUSB @Son@\n1 WIFE @Niece@\n",
        )
        .unwrap();
        let layout = Layout::build(&db, "@Me@");
        let (son, niece) = (layout.positions["@Son@"], layout.positions["@Niece@"]);
        assert!(niece.y - son.y > DY * 0.5);
        let path = &layout.strays[&("@F3@".to_owned(), "@Son@".to_owned())];
        assert_eq!(path[0][0], son + vec2(0., CARD.y * 0.5));
        // No line of the family runs through a card.
        for edge in &layout.edges[layout.family_edges["@F3@"].clone()] {
            for pos in layout.positions.values() {
                let card = Rect::from_center_size(pos.to_pos2(), CARD - vec2(4., 4.));
                let line = Rect::from_two_pos(edge[0].to_pos2(), edge[1].to_pos2());
                assert!(
                    !line.intersects(card)
                        || card.contains(edge[0].to_pos2())
                        || card.contains(edge[1].to_pos2()),
                    "{edge:?} går genom ett kort"
                );
            }
        }
        assert!(layout.trace("@Niece@").people.contains("@Me@"));
    }

    #[test]
    fn a_family_inside_a_shared_lone_parent_family_gets_the_shared_line() {
        // C fits inside B, and B shares A's line, so C must reach A's line.
        let db = crate::archive::parse(
            "0 @Me@ INDI\n1 FAMS @A@\n1 FAMS @B@\n1 FAMS @C@\n\
             0 @X@ INDI\n1 FAMC @A@\n0 @Y@ INDI\n1 FAMC @B@\n\
             0 @K@ INDI\n1 FAMC @C@\n1 FAMC @B@\n\
             0 @A@ FAM\n1 WIFE @Me@\n1 CHIL @X@\n\
             0 @B@ FAM\n1 WIFE @Me@\n1 CHIL @Y@\n1 CHIL @K@\n\
             0 @C@ FAM\n1 WIFE @Me@\n1 CHIL @K@\n",
        )
        .unwrap();
        let layout = Layout::build(&db, "@Me@");
        for fid in ["@A@", "@B@", "@C@"] {
            assert!(layout.connectors.contains_key(fid), "{fid} saknar linje");
        }
        assert!(layout.trace("@K@").people.contains("@Me@"));
    }

    #[test]
    fn a_family_inside_another_draws_no_lines_and_a_lone_parent_shares_one_line() {
        let db = crate::archive::parse(
            "0 @Me@ INDI\n1 FAMS @F@\n1 FAMS @Part@\n0 @Wife@ INDI\n1 FAMS @F@\n\
             0 @Kid@ INDI\n1 FAMC @F@\n1 FAMC @Part@\n1 FAMS @K1@\n1 FAMS @K2@\n\
             0 @P1@ INDI\n1 FAMS @K1@\n0 @P2@ INDI\n1 FAMS @K2@\n\
             0 @G1@ INDI\n1 FAMC @K1@\n0 @G2@ INDI\n1 FAMC @K2@\n\
             0 @F@ FAM\n1 HUSB @Me@\n1 WIFE @Wife@\n1 CHIL @Kid@\n\
             0 @Part@ FAM\n1 HUSB @Me@\n1 CHIL @Kid@\n\
             0 @K1@ FAM\n1 WIFE @Kid@\n1 HUSB @P1@\n1 CHIL @G1@\n\
             0 @K2@ FAM\n1 WIFE @Kid@\n1 HUSB @P2@\n1 CHIL @G2@\n",
        )
        .unwrap();
        let layout = Layout::build(&db, "@Me@");
        assert!(!layout.family_edges.contains_key("@Part@"));
        let fork = |fid: &str| match layout.connectors[fid] {
            Connector::Fork(junction, y, _) => (junction, y),
            Connector::Rail(_) => panic!("ingen gaffel"),
        };
        assert_eq!(fork("@K1@"), fork("@K2@"));
        assert!(layout.trace("@G2@").people.contains("@Me@"));
    }

    #[test]
    fn siblings_can_be_left_out_but_are_still_counted() {
        let db = big_family();
        let layout = Layout::with_options(&db, "@Me@", false, 2);
        assert_eq!(layout.side_counts[0], 3);
        for sibling in ["@Old@", "@Young1@", "@Young2@"] {
            assert!(!layout.positions.contains_key(sibling));
        }
        assert_eq!(layout.positions["@Wife@"].x, DX);
        assert!(layout.positions.contains_key("@Dad@") && layout.positions.contains_key("@Kid@"));
    }
}

#[cfg(test)]
mod step_family_tests {
    use super::*;

    /// Like Ingeborg, Gottfrid and Anders Erik: the mother Augusta has a
    /// daughter with an unknown man and a son with Anders Erik.
    fn mixed_family() -> Archive {
        crate::archive::parse(
            "0 @Augusta@ INDI\n1 SEX F\n0 @NN@ INDI\n1 SEX M\n0 @AndersErik@ INDI\n1 SEX M
0 @Ingeborg@ INDI\n1 SEX F\n0 @Gottfrid@ INDI\n1 SEX M\n0 @Bror@ INDI\n1 SEX M
0 @F1@ FAM\n1 HUSB @NN@\n1 WIFE @Augusta@\n1 CHIL @Ingeborg@
0 @F2@ FAM\n1 HUSB @AndersErik@\n1 WIFE @Augusta@\n1 CHIL @Gottfrid@\n1 CHIL @Bror@
0 @F3@ FAM\n1 HUSB @AndersErik@\n1 WIFE @Augusta@\n1 CHIL @Sven@
0 @Sven@ INDI\n1 SEX M",
        )
        .unwrap()
    }

    #[test]
    fn half_siblings_hang_from_the_shared_parent() {
        let db = mixed_family();
        let layout = Layout::build(&db, "@Gottfrid@");
        assert_eq!(layout.relation_label("@Ingeborg@"), "Halvsyskon");
        assert_eq!(layout.relation_label("@Bror@"), "Syskon");
        // Another record for the same couple holds full siblings.
        assert_eq!(layout.relation_label("@Sven@"), "Syskon");
        let (half, me) = (
            layout.positions["@Ingeborg@"],
            layout.positions["@Gottfrid@"],
        );
        assert_eq!(half.y, me.y);
        assert!(half.x < layout.positions["@Bror@"].x);
        assert_eq!(layout.side_counts[0], 3);
        assert!(layout.family_edges.contains_key("@F1@"));
        // The trace goes through the mother, not past the unknown father.
        let trace = layout.trace("@Ingeborg@");
        assert!(trace.people.contains("@Augusta@") && !trace.people.contains("@NN@"));
    }

    #[test]
    fn stepchildren_hang_from_the_partner() {
        let db = mixed_family();
        let layout = Layout::build(&db, "@AndersErik@");
        assert_eq!(layout.relation_label("@Ingeborg@"), "Styvbarn");
        let step = layout.positions["@Ingeborg@"];
        assert_eq!(step.y, DY);
        assert!(
            layout
                .positions
                .values()
                .filter(|p| p.y == DY)
                .all(|p| p.x <= step.x)
        );
        assert!(layout.family_edges.contains_key("@F1@"));
        assert!(!layout.positions.contains_key("@NN@"));
        let trace = layout.trace("@Ingeborg@");
        assert!(trace.people.contains("@Augusta@"));
    }
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    #[test]
    fn groups_long_kinship_codes_in_pairs_from_the_focus() {
        let mut ged = String::new();
        for (i, sex) in "MMFFMFMFFM".chars().enumerate() {
            ged.push_str(&format!("0 @P{i}@ INDI\n1 SEX {sex}\n"));
            if i > 0 {
                ged.push_str(&format!("1 FAMS @F{i}@\n"));
            }
            if i < 9 {
                ged.push_str(&format!("1 FAMC @F{}@\n", i + 1));
            }
        }
        let db = crate::archive::parse(&ged).unwrap();
        let up = Layout::build(&db, "@P0@");
        assert_eq!(up.relation_label("@P9@"), "fm mf mf mm f");
        assert_eq!(up.relation_label("@P8@"), "fm mf mf mm");
        let down = Layout::build(&db, "@P9@");
        assert_eq!(down.relation_label("@P0@"), "dd sd sd ds s");
    }

    #[test]
    fn trace_only_includes_the_hovered_branch() {
        let db=crate::archive::parse("0 @I@ INDI\n1 FAMC @A@\n0 @P@ INDI\n1 SEX M\n1 FAMS @A@\n1 FAMC @B@\n0 @Q@ INDI\n1 SEX F\n1 FAMS @A@\n0 @G@ INDI\n1 SEX F\n1 FAMS @B@\n0 @S@ INDI\n1 SEX F\n1 FAMC @A@").unwrap();
        let layout = Layout::build(&db, "@I@");
        let trace = layout.trace("@G@");
        assert_eq!(layout.relation_label("@G@"), "fm");
        assert_eq!(trace.people, HashSet::from(["@I@", "@P@", "@G@"]));
        assert_eq!(trace.edges.len(), 8);
        assert_eq!(layout.relation_label("@S@"), "Syskon");
        let reverse = Layout::build(&db, "@G@");
        assert_eq!(reverse.relation_label("@S@"), "sd");
        assert_eq!(reverse.relation_label("@I@"), "s?");
    }
}

//! Whether the elements inside another are those its schema asks for, in that order.

use std::collections::BTreeSet;

use crate::schema::{Def, Name, Part, Particle, Schema, Wild};

/// How far the elements of a parent fit.
#[derive(Debug)]
pub struct Fit<'a> {
    /// Whether they are all there, and nothing else.
    pub whole: bool,
    /// How many fit.
    pub reached: usize,
    /// What could come after those.
    pub next: Vec<(Name, Def<'a>)>,
    /// The namespaces of which any element could come next as well.
    pub any: Vec<Wild>,
}

struct Matcher<'s, 'a> {
    schema: &'s Schema<'a>,
    children: &'s [Name],
    reached: usize,
    next: Vec<(Name, Def<'a>)>,
    any: Vec<Wild>,
}

/// Compares `children` with what `content` asks for.
pub fn fit<'a>(schema: &Schema<'a>, content: &Particle<'a>, children: &[Name]) -> Fit<'a> {
    let mut matcher = Matcher {
        schema,
        children,
        reached: 0,
        next: Vec::new(),
        any: Vec::new(),
    };
    let ends = matcher.repeated(content, &BTreeSet::from([0]));
    Fit {
        whole: ends.contains(&children.len()),
        reached: matcher.reached,
        next: matcher.next,
        any: matcher.any,
    }
}

type Places = BTreeSet<usize>;

impl<'a> Matcher<'_, 'a> {
    fn reach(&mut self, at: usize) {
        if at > self.reached {
            self.reached = at;
            self.next.clear();
            self.any.clear();
        }
    }

    /// Whether the child at `at` can be the element `name`; notes that it is asked for if not.
    fn takes(&mut self, name: &Name, def: Def<'a>, at: usize) -> bool {
        // The usual case needs no list.
        let abstract_one = def.node.attribute("abstract") == Some("true");
        let child = self.children.get(at);
        if child == Some(name) && !abstract_one {
            return true;
        }
        let all = self.schema.standing_for(name, def);
        if all.iter().any(|(one, _)| Some(one) == child) {
            return true;
        }
        if at == self.reached {
            for one in all {
                if !self.next.iter().any(|(known, _)| *known == one.0) {
                    self.next.push(one);
                }
            }
        }
        false
    }

    /// Where `particle`, as often as it may be, can end when it starts at one of `from`.
    fn repeated(&mut self, particle: &Particle<'a>, from: &Places) -> Places {
        let mut ends = if particle.min == 0 {
            from.clone()
        } else {
            Places::new()
        };
        let mut current = from.clone();
        let mut times = 0;
        while times < particle.max && !current.is_empty() {
            times += 1;
            let next = self.once(&particle.part, &current);
            if times < particle.min {
                // What takes nothing takes nothing the next time either.
                if next == current {
                    times = particle.min.max(times);
                    ends.extend(&next);
                }
                current = next;
                continue;
            }
            current = next.difference(&ends).copied().collect();
            ends.extend(&next);
        }
        ends
    }

    fn once(&mut self, part: &Part<'a>, from: &Places) -> Places {
        match part {
            Part::Element(name, def) => {
                let mut ends = Places::new();
                for at in from {
                    if self.takes(name, *def, *at) {
                        self.reach(at + 1);
                        ends.insert(at + 1);
                    }
                }
                ends
            }
            Part::Any(wild) => {
                if from.contains(&self.reached) && !self.any.contains(wild) {
                    self.any.push(wild.clone());
                }
                let ends: Places = from
                    .iter()
                    .filter(|at| {
                        self.children
                            .get(**at)
                            .is_some_and(|(uri, _)| wild.accepts(uri))
                    })
                    .map(|at| at + 1)
                    .collect();
                if let Some(last) = ends.last() {
                    self.reach(*last);
                }
                ends
            }
            Part::Sequence(all) => all
                .iter()
                .fold(from.clone(), |at, particle| self.repeated(particle, &at)),
            Part::Choice(all) => {
                let mut ends = Places::new();
                for particle in all {
                    ends.extend(self.repeated(particle, from));
                }
                ends
            }
            Part::All(all) => from.iter().filter_map(|at| self.all(all, *at)).collect(),
        }
    }

    /// The elements `all` in any order from `at` on; where they end, if none is missing.
    fn all(&mut self, all: &[Particle<'a>], mut at: usize) -> Option<usize> {
        let mut times = vec![0; all.len()];
        loop {
            let mut taken = false;
            for (particle, times) in all.iter().zip(&mut times) {
                if *times < particle.max
                    && at < self.children.len()
                    && let Part::Element(name, def) = &particle.part
                    && self.takes(name, *def, at)
                {
                    *times += 1;
                    at += 1;
                    self.reach(at);
                    taken = true;
                    break;
                }
            }
            if !taken {
                break;
            }
        }
        // What is left can come next.
        for (particle, times) in all.iter().zip(&times) {
            if let Part::Element(name, def) = &particle.part
                && *times < particle.max
                && at == self.children.len()
            {
                self.takes(name, *def, at);
            }
        }
        let missing = all.iter().zip(&times).any(|(p, times)| *times < p.min);
        (!missing).then_some(at)
    }
}

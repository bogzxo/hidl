//! Workloads as games have them: many small objects, lists that grow and
//! shrink, decisions, methods and lookups. Each stands beside the Rust one
//! would write for the same, and both have to come to the same number.
use super::*;

/// Measures `run(n)` of a script and its twin in Rust, plain and with the NaNs
/// of HIDL.
pub(super) fn game(
    name: &'static str,
    cfg: &BenchConfig,
    source: &str,
    twin: fn(i64) -> Score,
    exact: fn(i64) -> Score,
) -> PairedComparison {
    let mut m = Machines::checked(source, cfg.profile);
    let n = cfg.game_ticks;
    for vm in [&mut m.t0, &mut m.t1, &mut m.t2s] {
        vm.bindings_mut().install_math().expect("math");
    }
    let rust = |run: fn(i64) -> Score| {
        move || {
            let mut d = Digest::default();
            match run(black_box(n)) {
                Score::Int(x) => d.write_i64(x),
                Score::Float(x) => d.write_f32(x),
            }
            d.finish()
        }
    };
    measure_paired_with_aot(
        "e",
        name,
        cfg.samples,
        || run_count(&mut m.t0, m.entry, n),
        Some(|| run_count(&mut m.t1, m.entry, n)),
        Some(|| run_count(&mut m.t2s, m.entry, n)),
        rust(twin),
        rust(exact),
    )
}

pub(super) enum Score {
    Int(i64),
    Float(f32),
}
pub(super) fn plain(x: f32) -> f32 {
    x
}

/// The numbers every script and twin here draws from.
pub(super) fn next(seed: i64) -> i64 {
    (seed * 1_103_515_245 + 12_345) % 2_147_483_648
}

/// Suite (e): `game_particles`, a fountain. Every tick makes new particles and
/// removes the old ones.
pub fn bench_particles(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Particle(x: f32, y: f32, ticks: int) { public:
            var at: vec2 = vec2(0.0, 0.0);
            var velocity: vec2 = vec2(x, y);
            var life: int = ticks;
        }
        func next(seed: int): int => (seed * 1103515245 + 12345) % 2147483648;
        func run(ticks: int): f32 {
            let dt: f32 = 0.015625;
            let all: list<Particle> = [];
            var seed: int = 7;
            var sum: f32 = 0.0;
            for (tick in 0..ticks) {
                for (i in 0..16) {
                    seed = next(seed);
                    let x = (seed / 65536 % 200) as f32 - 100.0;
                    seed = next(seed);
                    let y = (seed / 65536 % 100) as f32 + 150.0;
                    all.push(Particle(x, y, 20 + seed / 65536 % 40));
                }
                var i: int = 0;
                while (i < all.length) {
                    let p = all[i];
                    p.velocity = p.velocity - vec2(0.0, 400.0 * dt);
                    p.at = p.at + p.velocity * dt;
                    if (p.at.y < 0.0) {
                        p.at = vec2(p.at.x, 0.0);
                        p.velocity = vec2(p.velocity.x * 0.8, p.velocity.y * -0.5);
                    }
                    p.life -= 1;
                    if (p.life <= 0) {
                        sum = sum * 0.5 + p.at.x + p.at.y;
                        let last = all.pop();
                        if (i < all.length) { all[i] = last; }
                    } else {
                        i += 1;
                    }
                }
            }
            sum + all.length as f32
        }
    "#;
    struct Particle {
        at: [f32; 2],
        velocity: [f32; 2],
        life: i64,
    }
    fn twin(ticks: i64, c: impl Fn(f32) -> f32) -> Score {
        let dt = 0.015_625f32;
        // Objects of a script are behind a handle, and so are these.
        let mut all: Vec<Box<Particle>> = vec![];
        let (mut seed, mut sum) = (7, 0.0f32);
        for _ in 0..ticks {
            for _ in 0..16 {
                seed = next(seed);
                let x = (seed / 65536 % 200) as f32 - 100.0;
                seed = next(seed);
                let y = (seed / 65536 % 100) as f32 + 150.0;
                all.push(Box::new(Particle {
                    at: [0.0; 2],
                    velocity: [x, y],
                    life: 20 + seed / 65536 % 40,
                }));
            }
            let mut i = 0;
            while i < all.len() {
                let p = &mut all[i];
                p.velocity[1] = c(p.velocity[1] - 400.0 * dt);
                p.at = [0, 1].map(|k| c(p.at[k] + p.velocity[k] * dt));
                if p.at[1] < 0.0 {
                    p.at[1] = 0.0;
                    p.velocity = [c(p.velocity[0] * 0.8), c(p.velocity[1] * -0.5)];
                }
                p.life -= 1;
                if p.life <= 0 {
                    sum = c(sum * 0.5 + p.at[0] + p.at[1]);
                    all.swap_remove(i);
                } else {
                    i += 1;
                }
            }
        }
        Score::Float(sum + all.len() as f32)
    }
    game(
        "game_particles",
        cfg,
        SRC,
        |n| twin(n, plain),
        |n| twin(n, canonical_f32),
    )
}

/// Suite (e): `game_bodies`, five bodies that pull at each other, vectors and
/// no whole numbers.
pub fn bench_bodies(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Body(position: vec3, velocity: vec3, mass: float) {
        public:
            var pos: vec3 = position;
            var vel: vec3 = velocity;
            let m: float = mass;
        }
        func step(bodies: list<Body>, dt: float) {
            for i in 0..bodies.length {
                for j in i + 1..bodies.length {
                    let a = bodies[i];
                    let b = bodies[j];
                    let d = a.pos - b.pos;
                    let dist2 = dot(d, d) + 0.01;
                    let mag = dt / (dist2 * sqrt(dist2));
                    a.vel -= d * b.m * mag;
                    b.vel += d * a.m * mag;
                }
            }
            for body in bodies { body.pos += body.vel * dt; }
        }
        func run(ticks: int): f32 {
            var bodies: list<Body> = [];
            for i in 0..5 {
                bodies.push(Body(vec3(i, i * 2, 0), vec3(0, 0, 1), 1.0 + i));
            }
            for i in 0..ticks { step(bodies, 0.001); }
            let first = bodies[0].pos;
            first.x + first.y + first.z
        }
    "#;
    struct Body {
        pos: [f32; 3],
        vel: [f32; 3],
        m: f32,
    }
    fn twin(ticks: i64, c: impl Fn(f32) -> f32) -> Score {
        let dt = 0.001f32;
        let mut all: Vec<Box<Body>> = (0..5)
            .map(|i| i as f32)
            .map(|i| Box::new(Body { pos: [i, i * 2.0, 0.0], vel: [0.0, 0.0, 1.0], m: 1.0 + i }))
            .collect();
        for _ in 0..ticks {
            for i in 0..all.len() {
                for j in i + 1..all.len() {
                    let (left, right) = all.split_at_mut(j);
                    let (a, b) = (&mut left[i], &mut right[0]);
                    let d = [0, 1, 2].map(|k| c(a.pos[k] - b.pos[k]));
                    let dist2 = c(d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + 0.01);
                    let mag = c(dt / (dist2 * dist2.sqrt()));
                    a.vel = [0, 1, 2].map(|k| c(a.vel[k] - d[k] * b.m * mag));
                    b.vel = [0, 1, 2].map(|k| c(b.vel[k] + d[k] * a.m * mag));
                }
            }
            for body in &mut all {
                body.pos = [0, 1, 2].map(|k| c(body.pos[k] + body.vel[k] * dt));
            }
        }
        let [x, y, z] = all[0].pos;
        Score::Float(c(x + y + z))
    }
    game(
        "game_bodies",
        cfg,
        SRC,
        |n| twin(n, plain),
        |n| twin(n, canonical_f32),
    )
}

/// Suite (e): `game_party`, lists the compiler has no type for: units of
/// several classes in one list, walked by number, and a plain list of numbers.
pub fn bench_party(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        open class Unit(health: int) { public:
            var hp: int = health;
            var hits: int = 0;
        }
        class Healer(health: int): Unit(health) { var mana: int = 5; }
        func weakest(units: list<Unit>): int {
            var best: int = 0;
            var least: int = 1000000;
            for i in 0..units.length {
                let hp: int = units[i].hp;
                if (hp < least) { least = hp; best = i; }
            }
            best
        }
        func run(ticks: int): int {
            var units: list<Unit> = [];
            let damage = [3, 5, 2, 7];
            for i in 0..32 {
                if (i % 4 == 0) { units.push(Healer(100 + i)); } else { units.push(Unit(90 + i * 3)); }
            }
            for tick in 0..ticks {
                let unit = units[weakest(units)];
                unit.hp += 40;
                for i in 0..units.length {
                    let by: int = damage[(i + tick) % 4];
                    units[i].hp -= by;
                    units[i].hits += 1;
                }
            }
            var sum: int = 0;
            for unit in units { sum = sum * 3 + unit.hp + unit.hits; }
            sum
        }
    "#;
    struct Unit {
        hp: i64,
        hits: i64,
    }
    fn twin(ticks: i64) -> Score {
        let hp = |i: i64| if i % 4 == 0 { 100 + i } else { 90 + i * 3 };
        let mut units: Vec<Box<Unit>> = (0..32).map(|i| Box::new(Unit { hp: hp(i), hits: 0 })).collect();
        let damage = black_box(vec![3, 5, 2, 7]);
        for tick in 0..ticks {
            let (mut best, mut least) = (0, 1_000_000);
            for (i, unit) in units.iter().enumerate() {
                if unit.hp < least {
                    (least, best) = (unit.hp, i);
                }
            }
            units[best].hp += 40;
            for (i, unit) in units.iter_mut().enumerate() {
                unit.hp -= damage[(i + tick as usize) % 4];
                unit.hits += 1;
            }
        }
        // The script would stop at an overflow, which 32 units do not reach.
        Score::Int(units.iter().fold(0, |sum, unit| sum * 3 + unit.hp + unit.hits))
    }
    game("game_party", cfg, SRC, twin, twin)
}

/// Suite (e): `game_paths`, the shortest way through a dungeon of 32 × 32
/// tiles, one search a tick.
pub fn bench_paths(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        func next(seed: int): int => (seed * 1103515245 + 12345) % 2147483648;
        func search(walls: list<int>, cost: list<int>, open: list<int>, from: int, to: int): int {
            for (i in 0..1024) { cost[i] = -1; }
            while (open.length > 0) { open.pop(); }
            cost[from] = 0;
            open.push(from);
            var head: int = 0;
            while (head < open.length) {
                let at = open[head];
                head += 1;
                if (at == to) { return cost[at]; }
                let x = at % 32;
                let y = at / 32;
                for (d in 0..4) {
                    var nx: int = x;
                    var ny: int = y;
                    if (d == 0) { nx += 1; } else if (d == 1) { nx -= 1; } else if (d == 2) { ny += 1; } else { ny -= 1; }
                    if (nx < 0 || ny < 0 || nx >= 32 || ny >= 32) { continue; }
                    let n = ny * 32 + nx;
                    if (walls[n] == 1 || cost[n] >= 0) { continue; }
                    cost[n] = cost[at] + 1;
                    open.push(n);
                }
            }
            -1
        }
        func run(ticks: int): int {
            let walls: list<int> = [];
            let cost: list<int> = [];
            let open: list<int> = [];
            var seed: int = 3;
            for (i in 0..1024) {
                seed = next(seed);
                walls.push(seed / 65536 % 4 == 0 ? 1 : 0);
                cost.push(0);
            }
            var sum: int = 0;
            for (tick in 0..ticks) {
                seed = next(seed);
                let from = seed / 65536 % 1024;
                seed = next(seed);
                sum = sum * 3 % 1000003 + search(walls, cost, open, from, seed / 65536 % 1024);
            }
            sum
        }
    "#;
    fn search(
        walls: &[i64],
        cost: &mut [i64],
        open: &mut Vec<usize>,
        from: usize,
        to: usize,
    ) -> i64 {
        cost.fill(-1);
        open.clear();
        cost[from] = 0;
        open.push(from);
        let mut head = 0;
        while head < open.len() {
            let at = open[head];
            head += 1;
            if at == to {
                return cost[at];
            }
            let (x, y) = (at as i64 % 32, at as i64 / 32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= 32 || ny >= 32 {
                    continue;
                }
                let n = (ny * 32 + nx) as usize;
                if walls[n] == 1 || cost[n] >= 0 {
                    continue;
                }
                cost[n] = cost[at] + 1;
                open.push(n);
            }
        }
        -1
    }
    fn twin(ticks: i64) -> Score {
        let mut seed = 3;
        let mut roll = |of: i64| {
            seed = next(seed);
            seed / 65536 % of
        };
        let walls: Vec<_> = (0..1024).map(|_| i64::from(roll(4) == 0)).collect();
        let (mut cost, mut open) = (vec![0; 1024], vec![]);
        let mut sum = 0;
        for _ in 0..ticks {
            let (from, to) = (roll(1024) as usize, roll(1024) as usize);
            sum = sum * 3 % 1_000_003 + search(&walls, &mut cost, &mut open, from, to);
        }
        Score::Int(sum)
    }
    game("game_paths", cfg, SRC, twin, twin)
}

/// Suite (e): `game_enemies`, 64 enemies that chase, hit and flee from a player
/// who runs in circles.
pub fn bench_enemies(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        enum Mood { Idle, Chase, Attack, Flee }
        class Enemy(place: vec2, pace: f32) { public:
            var at: vec2 = place;
            var speed: f32 = pace;
            var mood: Mood = Mood.Idle;
            var health: int = 100;
            var wait: int = 0;
            func toward(goal: vec2, dt: f32) {
                let way = goal - at;
                let far = sqrt(way.x * way.x + way.y * way.y);
                if (far > 0.001) { at = at + way * (speed * dt / far); }
            }
            func think(player: vec2, dt: f32): int {
                let way = player - at;
                let near = way.x * way.x + way.y * way.y;
                var hit: int = 0;
                match mood {
                    Mood.Idle => { if (near < 40000.0) { mood = Mood.Chase; } },
                    Mood.Chase => {
                        toward(player, dt);
                        if (near < 400.0) { mood = Mood.Attack; wait = 10; }
                        else if (near > 90000.0) { mood = Mood.Idle; }
                    },
                    Mood.Attack => {
                        wait -= 1;
                        if (wait <= 0) {
                            health -= 35;
                            mood = health < 40 ? Mood.Flee : Mood.Chase;
                            hit = 5;
                        }
                    },
                    Mood.Flee => {
                        toward(at - way, dt);
                        health += 1;
                        if (health >= 100) { mood = Mood.Idle; }
                    },
                };
                hit
            }
        }
        func run(ticks: int): f32 {
            let dt: f32 = 0.015625;
            let enemies: list<Enemy> = [];
            for (i in 0..64) {
                enemies.push(Enemy(vec2((i % 8) as f32 * 60.0, (i / 8) as f32 * 60.0), 80.0 + (i % 7) as f32 * 10.0));
            }
            var player: vec2 = vec2(200.0, 0.0);
            var turn: vec2 = vec2(2.0, 0.0);
            var damage: int = 0;
            for (tick in 0..ticks) {
                turn = vec2(turn.x - turn.y * 0.01, turn.y + turn.x * 0.01);
                player = player + turn;
                for (enemy in enemies) { damage += enemy.think(player, dt); }
            }
            var sum: f32 = damage as f32;
            for (enemy in enemies) { sum = sum * 0.5 + enemy.at.x + enemy.at.y + enemy.health as f32; }
            sum
        }
    "#;
    enum Mood {
        Idle,
        Chase,
        Attack,
        Flee,
    }
    struct Enemy {
        at: [f32; 2],
        speed: f32,
        mood: Mood,
        health: i64,
        wait: i64,
    }
    impl Enemy {
        fn toward(&mut self, goal: [f32; 2], dt: f32, c: &impl Fn(f32) -> f32) {
            let way = [0, 1].map(|k| goal[k] - self.at[k]);
            let far = (way[0] * way[0] + way[1] * way[1]).sqrt();
            if far > 0.001 {
                self.at = [0, 1].map(|k| c(self.at[k] + way[k] * (self.speed * dt / far)));
            }
        }
        fn think(&mut self, player: [f32; 2], dt: f32, c: &impl Fn(f32) -> f32) -> i64 {
            let way = [0, 1].map(|k| player[k] - self.at[k]);
            let near = way[0] * way[0] + way[1] * way[1];
            match self.mood {
                Mood::Idle if near < 40000.0 => self.mood = Mood::Chase,
                Mood::Idle => {}
                Mood::Chase => {
                    self.toward(player, dt, c);
                    if near < 400.0 {
                        (self.mood, self.wait) = (Mood::Attack, 10);
                    } else if near > 90000.0 {
                        self.mood = Mood::Idle;
                    }
                }
                Mood::Attack => {
                    self.wait -= 1;
                    if self.wait <= 0 {
                        self.health -= 35;
                        self.mood = if self.health < 40 {
                            Mood::Flee
                        } else {
                            Mood::Chase
                        };
                        return 5;
                    }
                }
                Mood::Flee => {
                    self.toward([0, 1].map(|k| self.at[k] - way[k]), dt, c);
                    self.health += 1;
                    if self.health >= 100 {
                        self.mood = Mood::Idle;
                    }
                }
            }
            0
        }
    }
    fn twin(ticks: i64, c: impl Fn(f32) -> f32) -> Score {
        let dt = 0.015_625f32;
        let enemy = |i: i64| Enemy {
            at: [(i % 8) as f32 * 60.0, (i / 8) as f32 * 60.0],
            speed: 80.0 + (i % 7) as f32 * 10.0,
            mood: Mood::Idle,
            health: 100,
            wait: 0,
        };
        let mut enemies: Vec<_> = (0..64).map(|i| Box::new(enemy(i))).collect();
        let (mut player, mut turn) = ([200.0f32, 0.0], [2.0f32, 0.0]);
        let mut damage = 0;
        for _ in 0..ticks {
            turn = [turn[0] - turn[1] * 0.01, turn[1] + turn[0] * 0.01];
            player = [player[0] + turn[0], player[1] + turn[1]];
            for enemy in &mut enemies {
                damage += enemy.think(player, dt, &c);
            }
        }
        let sum = |sum: f32, e: &Box<Enemy>| sum * 0.5 + e.at[0] + e.at[1] + e.health as f32;
        Score::Float(enemies.iter().fold(damage as f32, sum))
    }
    game(
        "game_enemies",
        cfg,
        SRC,
        |n| twin(n, plain),
        |n| twin(n, canonical_f32),
    )
}

/// Suite (e): `game_tiles`, 64 bodies that run and jump over a map of tiles.
pub fn bench_tiles(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        class Level(columns: int, cells: list<int>) { public:
            func solid(x: f32, y: f32): bool {
                let cx = x as int / 16;
                let cy = y as int / 16;
                if (x < 0.0 || y < 0.0 || cx >= columns || cy >= 16) { return true; }
                cells[cy * columns + cx] == 1
            }
            func hits(x: f32, y: f32): bool =>
                solid(x - 6.0, y - 7.0) || solid(x + 6.0, y - 7.0) || solid(x - 6.0, y + 7.0) || solid(x + 6.0, y + 7.0);
        }
        class Runner(start: f32, pace: f32) { public:
            var x: f32 = start;
            var y: f32 = 40.0;
            var vx: f32 = pace;
            var vy: f32 = 0.0;
            var ground: bool = false;
            func tick(level: Level, dt: f32) {
                vy = min(vy + 900.0 * dt, 400.0);
                let nx = x + vx * dt;
                if (level.hits(nx, y)) {
                    if (ground) { vy = -260.0; }
                    if (level.hits(nx, y - 40.0)) { vx = -vx; }
                } else { x = nx; }
                let ny = y + vy * dt;
                ground = false;
                if (level.hits(x, ny)) {
                    ground = vy > 0.0;
                    vy = 0.0;
                } else { y = ny; }
            }
        }
        func run(ticks: int): f32 {
            let cells: list<int> = [];
            for (y in 0..16) {
                for (x in 0..64) {
                    cells.push(y == 15 || y == 13 && x % 7 == 3 || y == 9 && x % 5 < 2 ? 1 : 0);
                }
            }
            let level = Level(64, cells);
            let runners: list<Runner> = [];
            for (i in 0..64) { runners.push(Runner(24.0 + i as f32 * 15.0, 60.0 + (i % 9) as f32 * 10.0)); }
            for (tick in 0..ticks) {
                for (runner in runners) { runner.tick(level, 0.015625); }
            }
            var sum: f32 = 0.0;
            for (runner in runners) { sum = sum * 0.5 + runner.x + runner.y; }
            sum
        }
    "#;
    struct Level {
        columns: i64,
        cells: Vec<i64>,
    }
    impl Level {
        fn solid(&self, x: f32, y: f32) -> bool {
            let (cx, cy) = (x as i64 / 16, y as i64 / 16);
            x < 0.0
                || y < 0.0
                || cx >= self.columns
                || cy >= 16
                || self.cells[(cy * self.columns + cx) as usize] == 1
        }
        fn hits(&self, x: f32, y: f32) -> bool {
            let corners = [(-6.0, -7.0), (6.0, -7.0), (-6.0, 7.0), (6.0, 7.0)];
            corners.iter().any(|(dx, dy)| self.solid(x + dx, y + dy))
        }
    }
    struct Runner {
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        ground: bool,
    }
    fn twin(ticks: i64, c: impl Fn(f32) -> f32) -> Score {
        let dt = 0.015_625f32;
        let cell = |i: i64| {
            let (x, y) = (i % 64, i / 64);
            i64::from(y == 15 || y == 13 && x % 7 == 3 || y == 9 && x % 5 < 2)
        };
        let level = Level {
            columns: 64,
            cells: (0..1024).map(cell).collect(),
        };
        let runner = |i: i64| Runner {
            x: 24.0 + i as f32 * 15.0,
            y: 40.0,
            vx: 60.0 + (i % 9) as f32 * 10.0,
            vy: 0.0,
            ground: false,
        };
        let mut runners: Vec<_> = (0..64).map(|i| Box::new(runner(i))).collect();
        for _ in 0..ticks {
            for r in &mut runners {
                r.vy = c((r.vy + 900.0 * dt).min(400.0));
                let nx = r.x + r.vx * dt;
                if level.hits(nx, r.y) {
                    if r.ground {
                        r.vy = -260.0;
                    }
                    if level.hits(nx, r.y - 40.0) {
                        r.vx = -r.vx;
                    }
                } else {
                    r.x = c(nx);
                }
                let ny = r.y + r.vy * dt;
                r.ground = false;
                if level.hits(r.x, ny) {
                    r.ground = r.vy > 0.0;
                    r.vy = 0.0;
                } else {
                    r.y = c(ny);
                }
            }
        }
        Score::Float(runners.iter().fold(0.0, |sum, r| sum * 0.5 + r.x + r.y))
    }
    game(
        "game_tiles",
        cfg,
        SRC,
        |n| twin(n, plain),
        |n| twin(n, canonical_f32),
    )
}

/// Suite (e): `game_battle`, a battle by turns with stats, effects and loot,
/// which is counted by its name.
pub fn bench_battle(cfg: &BenchConfig) -> PairedComparison {
    const SRC: &str = r#"
        struct Stats { attack: int, armor: int, luck: int }
        union Effect { none, burn(turns: int, damage: int), stun(turns: int) }
        class Fighter(strength: Stats) { public:
            var stats: Stats = strength;
            var health: int = 200;
            var effect: Effect = Effect.none;
            func suffer(): bool {
                match effect {
                    burn(turns, damage) => {
                        health -= damage;
                        effect = turns > 1 ? Effect.burn(turns - 1, damage) : Effect.none;
                        true
                    },
                    stun(turns) => {
                        effect = turns > 1 ? Effect.stun(turns - 1) : Effect.none;
                        false
                    },
                    _ => true
                }
            }
        }
        func next(seed: int): int => (seed * 1103515245 + 12345) % 2147483648;
        func run(ticks: int): int {
            var seed: int = 11;
            let left: list<Fighter> = [];
            let right: list<Fighter> = [];
            for (i in 0..8) {
                left.push(Fighter(Stats { attack: 20 + i, armor: 4 + i % 3, luck: 10 + i }));
                right.push(Fighter(Stats { attack: 24 - i, armor: 6 - i % 4, luck: 5 + 2 * i }));
            }
            let names: list<text> = ["gold", "potion", "arrow", "gem"];
            let loot: map<text, int> = {};
            for (name in names) { loot[name] = 0; }
            var falls: int = 0;
            for (tick in 0..ticks) {
                for (i in 0..16) {
                    let one = i % 2 == 0 ? left[i / 2] : right[i / 2];
                    if (!one.suffer()) { continue; }
                    seed = next(seed);
                    let roll = seed / 65536;
                    let other = i % 2 == 0 ? right[roll % 8] : left[roll % 8];
                    var damage: int = one.stats.attack - other.stats.armor;
                    if (roll % 100 < one.stats.luck) { damage *= 2; }
                    other.health -= damage;
                    if (roll % 11 == 0) { other.effect = Effect.burn(3, 4); }
                    else if (roll % 13 == 0) { other.effect = Effect.stun(2); }
                    if (other.health <= 0) {
                        falls += 1;
                        other.health = 200;
                        other.effect = Effect.none;
                        let name = names[roll % 4];
                        loot[name] = (loot[name] ?? 0) + 1 + roll % 3;
                    }
                }
            }
            var sum: int = falls;
            for (name in names) { sum = sum * 31 + (loot[name] ?? 0); }
            for (one in left) { sum = sum * 7 % 1000003 + one.health; }
            for (one in right) { sum = sum * 7 % 1000003 + one.health; }
            sum
        }
    "#;
    enum Effect {
        None,
        Burn(i64, i64),
        Stun(i64),
    }
    struct Fighter {
        attack: i64,
        armor: i64,
        luck: i64,
        health: i64,
        effect: Effect,
    }
    impl Fighter {
        fn new(attack: i64, armor: i64, luck: i64) -> Box<Self> {
            Box::new(Self {
                attack,
                armor,
                luck,
                health: 200,
                effect: Effect::None,
            })
        }
        fn suffer(&mut self) -> bool {
            match self.effect {
                Effect::Burn(turns, damage) => {
                    self.health -= damage;
                    self.effect = if turns > 1 {
                        Effect::Burn(turns - 1, damage)
                    } else {
                        Effect::None
                    };
                    true
                }
                Effect::Stun(turns) => {
                    self.effect = if turns > 1 {
                        Effect::Stun(turns - 1)
                    } else {
                        Effect::None
                    };
                    false
                }
                Effect::None => true,
            }
        }
    }
    fn twin(ticks: i64) -> Score {
        let mut seed = 11;
        let mut left: Vec<_> = (0..8)
            .map(|i| Fighter::new(20 + i, 4 + i % 3, 10 + i))
            .collect();
        let mut right: Vec<_> = (0..8)
            .map(|i| Fighter::new(24 - i, 6 - i % 4, 5 + 2 * i))
            .collect();
        let names = ["gold", "potion", "arrow", "gem"].map(str::to_owned);
        let mut loot: BTreeMap<String, i64> = names.iter().map(|name| (name.clone(), 0)).collect();
        let mut falls = 0;
        for _ in 0..ticks {
            for i in 0..16 {
                let (ours, others) = if i % 2 == 0 {
                    (&mut left, &mut right)
                } else {
                    (&mut right, &mut left)
                };
                let one = &mut ours[i / 2];
                if !one.suffer() {
                    continue;
                }
                seed = next(seed);
                let roll = seed / 65536;
                let other = &mut others[(roll % 8) as usize];
                let mut damage = one.attack - other.armor;
                if roll % 100 < one.luck {
                    damage *= 2;
                }
                other.health -= damage;
                if roll % 11 == 0 {
                    other.effect = Effect::Burn(3, 4);
                } else if roll % 13 == 0 {
                    other.effect = Effect::Stun(2);
                }
                if other.health <= 0 {
                    falls += 1;
                    other.health = 200;
                    other.effect = Effect::None;
                    *loot.get_mut(&names[(roll % 4) as usize]).unwrap() += 1 + roll % 3;
                }
            }
        }
        let sum = names
            .iter()
            .fold(falls, |sum: i64, name| sum * 31 + loot[name]);
        let fighters = left.iter().chain(&right);
        Score::Int(fighters.fold(sum, |sum, one| sum * 7 % 1_000_003 + one.health))
    }
    game("game_battle", cfg, SRC, twin, twin)
}

/// Guards that walk between the corners of a square and look around on the way.
/// `watch` waits when a guard gets to a corner, `patrol` after every step.
const GUARDS: &str = r#"
    class Guard(id: int) { public:
        var at: vec2 = vec2((id % 40) as f32, (id / 40) as f32);
        var goal: int = id % 4;
        var seen: int = 0;
        func target(): vec2 {
            if (this.goal == 0) { return vec2(0.0, 0.0); }
            if (this.goal == 1) { return vec2(40.0, 0.0); }
            if (this.goal == 2) { return vec2(40.0, 40.0); }
            vec2(0.0, 40.0)
        }
        func step(): bool {
            let way = this.target() - this.at;
            let far = way.x * way.x + way.y * way.y;
            if (far < 0.25) { this.goal = (this.goal + 1) % 4; return true; }
            let length = sqrt(far);
            this.at += way * (0.2 / length);
            for (i in 0..8) {
                let x = this.at.x - (i * 5) as f32;
                let y = this.at.y - (i * 4) as f32;
                if (x * x + y * y < 30.0) { this.seen += i + 1; }
            }
            false
        }
    }
    func make(id: int): Guard => Guard(id);
    func seen(guard: Guard): int => guard.seen;
    func watch(guard: Guard, ticks: int): int {
        for (i in 0..ticks) {
            if (guard.step()) { await 3fr; }
        }
        guard.seen
    }
    func patrol(guard: Guard, ticks: int): int {
        for (i in 0..ticks) {
            guard.step();
            await 1fr;
        }
        guard.seen
    }
"#;

struct Watch {
    at: [f32; 2],
    goal: usize,
    seen: i64,
}
impl Watch {
    fn new(id: usize) -> Self {
        Self {
            at: [(id % 40) as f32, (id / 40) as f32],
            goal: id % 4,
            seen: 0,
        }
    }
    fn step(&mut self) -> bool {
        const CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
        let target = CORNERS[self.goal];
        let way = [target[0] - self.at[0], target[1] - self.at[1]];
        let far = way[0] * way[0] + way[1] * way[1];
        if far < 0.25 {
            self.goal = (self.goal + 1) % 4;
            return true;
        }
        let by = 0.2 / far.sqrt();
        self.at = [self.at[0] + way[0] * by, self.at[1] + way[1] * by];
        for i in 0..8 {
            let x = self.at[0] - (i * 5) as f32;
            let y = self.at[1] - (i * 4) as f32;
            if x * x + y * y < 30.0 {
                self.seen += i + 1;
            }
        }
        false
    }
}

/// Guards of whom each has a routine of its own, resumed when its time is over.
fn guards(
    cfg: &BenchConfig,
    name: &'static str,
    routine: &'static str,
    ticks: i64,
) -> PairedComparison {
    let program = compile_in(GUARDS, cfg.profile);
    let program = Arc::new(program);
    let jit = compiled(&program);
    let count = cfg.timer_count;
    let ids = ["make", routine].map(|f| program.lookup("bench.hor", f).expect("guards"));
    let run = |vm: &mut Vm| {
        let [make, routine] = ids;
        let mut total = 0;
        let mut open = 0;
        let mut take = |vm: &Vm, result: Result<Value, Trap>| match result {
            Err(Trap::Suspended(_)) => true,
            Ok(Value::Int(seen)) => {
                total += seen;
                false
            }
            other => panic!("a guard ended with {other:?} {:?}", vm.fault()),
        };
        for id in 0..count {
            let guard = vm.call(make, &[Value::Int(id as i64)]).expect("a guard");
            let result = vm.call(routine, &[guard, Value::Int(ticks)]);
            open += usize::from(take(vm, result));
        }
        while open > 0 {
            vm.advance_timers(1, Duration::ZERO).expect("advance");
            let ready: Vec<_> = vm.ready_timers().collect();
            for h in ready {
                let result = vm.resume(h, Value::Null);
                open -= usize::from(!take(vm, result));
            }
        }
        vm.finish_tick().expect("tick");
        let mut d = Digest::default();
        d.write_i64(total);
        d.finish()
    };
    let [mut t0, mut t1] = [(); 2].map(|()| {
        let mut vm = machine(program.clone());
        vm.bindings_mut().install_math().expect("math");
        vm
    });
    assert!(jit.install(&mut t1));
    let rust = || {
        let mut total = 0;
        for id in 0..count {
            let mut guard = Watch::new(black_box(id));
            for _ in 0..ticks {
                guard.step();
            }
            total += guard.seen;
        }
        let mut d = Digest::default();
        d.write_i64(total);
        d.finish()
    };
    measure_paired(
        "e",
        name,
        cfg.samples,
        || run(&mut t0),
        Some(|| run(&mut t1)),
        rust,
        rust,
    )
}
/// Suite (e): `game_watch`, routines that wait now and then.
pub fn bench_watch(cfg: &BenchConfig) -> PairedComparison {
    guards(cfg, "game_watch", "watch", 3 * cfg.game_ticks)
}
/// Suite (e): `game_patrol`, routines that wait after every step.
pub fn bench_patrol(cfg: &BenchConfig) -> PairedComparison {
    guards(cfg, "game_patrol", "patrol", cfg.game_ticks)
}

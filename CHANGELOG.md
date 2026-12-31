# Change log

What is new in HIDL, and what a script or a project has to change when it takes a new version.

## Release 5.2.1, 31 December 2026

No changes to the language.

- On macOS and Linux, `hidl` raises the system's limit of open files when it starts.

## Release 5.2, 31 December 2026

### New

- **Fixed-update catch-up budget.** `fixed_update_budget_share` in `project.hor` defaults to `0.5`, also for existing projects. When the budget runs out, simulation runs slower than real time and remaining catch-up ticks are dropped.
- **Materials in files.** `materials/brick.material.hor` contains `material Brick { roughness: 0.9 }`, and `material WetBrick: materials.brick { roughness: 0.2 }` builds on it. `Material3D wall { material: "materials/brick.material.hor" }` uses one, and fields next to it override those of the file. Scripts find them behind `materials.`.
- **More of a surface.** `Material3D` has height maps with parallax, detail textures, a second material as a `layer`, fabric with weave, uneven yarn and fuzz, sheer fabric, skin and brushed metal.
- **Wear.** `wear: { effects: [{ effect: scratches }] }` in a material adds scratches, scuffs, worn edges, creases, cracks, stains, dust, rust or peeling paint. Each effect has the presets `light`, `used` and `old`. `me.look.wear.amount` changes how worn an object is while the game runs, and `wear` of a `Garment3D` does the same for one garment.
- **Clothes.** `clothes/jacket.garment.hor` names the model, the slot and the material of a garment, `Garment3D jacket { garment: "clothes/jacket.garment.hor" }` puts it on a figure, and `me.outfit.wear(garments.jacket)` of an `Outfit3D` changes it while the game runs.
- **Paths carry road surfaces, models and tubes.** `Road3D` can draw a surface and connect crossing roads. `PathMesh3D { fit: bend }` bends a model along the path. `Tube3D` makes cables, ropes and pipes.
- **Growth on models.** `Growth3D moss { material: "materials/moss.material.hor", amount: 0.5 }` beside a `Mesh3D` covers it with moss or lichen. `plants` names models that stand in the cover, and `climbs: true` lets them grow upward from `roots`, for example ivy. An entity can have several.
- **Buildings and kits.** `FloorPlan3D` builds rooms and a roof along a closed `Path3D`. Its children use `Opening3D` for doors and windows. `BlockMesh3D` reads an edited shape file, and `KitPiece3D` names the matching sides of prefabs that fit together.
- **Paths can have sharp corners.** `Path3D way { corners: sharp }` joins the points with straight lines.
- **Games can use full screen.** `fullscreen: true` in `project.hor` starts a game in full screen on Windows, Linux and macOS. `set_fullscreen(on)` in a script switches while the game runs, and `is_fullscreen()` returns the current state, also after the player used the window's own button.
- **Cuts and ruins.** `Cut3D` removes a region from the model or block of its entity, and `Ruin3D` holds the settings of a damaged building. Hex applies both and stores the result in files.
- **Terrain edit layers.** `TerrainEditLayer3D` holds height differences on top of a sculpted `Terrain3D`.
- **Sounds for areas.** `AudioArea3D` plays a sound within a box or an ellipsoid.
- **Layers and outfits.** `layer` in a `.garment.hor` file sets the order of garments that are worn over each other. An `.outfit.hor` file stores a combination of garments.
- **Soft motion.** `soft_motion: false` in `project.hor` turns off the soft motion of animated characters. The default is `true`.
- **Shape keys.** `set_shape_weight(name, weight)` and `clear_shape_weight(name)` of an animator change the shape keys of its model. `shape_names` and `shape_weights` return what the model has.

### What a project has to change

- **`Fence3D` is now `PathMesh3D`**, and `FenceSide3D` is `PathSide3D`. The fields keep their names. Convert All in Project doesn't rename them.
- **Fields of `Material3D` are in groups, and `tile_size` replaces `triplanar`.** The check names the new place, and the editor rewrites all old fields of a material with one quick fix. "Convert All in Project" does it for every scene, prefab and script of the project at once.

  | Before | Now |
  | --- | --- |
  | `base_color_map`, `normal_map`, `orm_map`, `emissive_map` | `maps: { base_color, normal, orm, emissive }` |
  | `emissive`, `emissive_strength` | `emission: { color, strength }` |
  | `clearcoat`, `clearcoat_roughness` | `coat: { strength, roughness }` |
  | `opacity`, `ior` | `glass: { opacity, ior }` |
  | `triplanar: true, uv_scale: (0.5, 0.5)` | `tile_size: 2` |

## Release 5.1.1, 30 December 2026

No changes to the language or its tools. The packages have the version of Hex 5.1.1.

## Release 5.1, 30 December 2026

### New

- **A game can simulate the next frame while the last one is rendered.** `simulate_ahead: true` in `project.hor` turns it on. This can raise the frame rate of games limited by the CPU and adds up to one frame of input delay. `simulate_ahead(false)` in a script turns it off while the game runs. The default is `false`.
- **Large 3D scenes are loaded in cells.** `loading: always` keeps an entity in memory everywhere and `loading: near` loads it with its cell, `auto` decides by itself. A `Streaming3D` sets the distance, and `await world.load_around(place)` loads a place before something goes there.
- **A scene can contain other scenes.** `Area3D area { scene: "scenes/Harbor.scene.hor" }` adds a 3D scene file below its entity, which can still be opened and played alone.
- **A mesh can cast a shadow without being drawn.** `cast_shadows: only` on the `Mesh3D` of a first-person player keeps the body out of its own camera and its shadow on the ground.
- **Strands of hair.** `Hair3D hair { groom: "models/figure.groom" }` draws the hair of a figure as strands in place of its hair cards. `color`, `tip_color`, `gloss`, `density`, `length`, `thickness`, `tip_thickness`, `clumping`, `wave`, `wave_length`, `frizz`, `root_darkness` and `variation` set the look. `fringe`, `crown`, `sides`, `nape` and `tail` have a `density` and a `length` of their own.
- **Fog in one place.** `FogVolume3D mist { shape: sphere, size: (14, 2, 10), density: 0.15 }` adds mist over a pond or dust in a beam of light, and `fog: { shafts: 1.4 }` sets the strength of light shafts.
- **A landscape from a seed.** `Landscape3D land { biome: "prefabs/forest.prefab.hor", seed: 7 }` generates hills, rivers, forest and meadows and loads them around the camera. The biome is a prefab with a `TreeStand3D` for each group of trees, a `GroundCover3D` for each plant or stone, and the ground. The check reports what a biome lacks.
- **Roads and fences.** `Road3D` levels and paints the terrain below a `Path3D`, `Fence3D` repeats a model along one.
- **Terrain by rule.** `altitude_min` and `altitude_max` of a `TerrainLayer3D` cover the terrain by height, as `slope_min` does by slope. `TerrainHole3D` cuts an opening into the terrain.
- **`Scatter3D`** holds the settings with which Hex and agents place many models at random.
- **Imported models break.** `repair: true` of a `Breakable3D` closes open and flat models before they are cut, `pattern` and `center` choose where the cuts go, `anchored` keeps chunks in place, `lifetime` removes loose ones, and `baked` loads chunks that Hex has written to a file.
- **Characters have secondary motion.** Every model with an `Animator3D` and a known skeleton leans into starts and stops, bends its knees on landing, breathes, and moves its soft tissue, hair and skirts. A `SoftMotion3D` beside the `Mesh3D` changes how much, and `amount: 0` turns it off.

### What a project has to change

- **`cast_shadows` of a `Mesh3D` is `on`, `off` or `only`.** `true` is `on` and `false` is `off`. The check says which one to write, and the editor can put it in. Lights, sprites and `PlantKind3D` keep `true` and `false`.
- **Characters have secondary motion by default,** as described above. A `SoftMotion3D` with `amount: 0` beside the `Mesh3D` turns it off.
- **New water looks like that of the generated landscape.** Without values of their own `Water3D` and `River3D` have `visibility: 1.25` and `color: (0.063, 0.103, 0.089, 1)`. For the water as it was, write `color: (0.19, 0.44, 0.41, 1)` with `visibility: 5` for a lake or `visibility: 3` for a river.

## Release 18

### What a project has to change

- **The range of a number stands behind its type.** `max_health: int in 0 to 100 = 30` takes the place of `@range(0, 100)`, which is gone. The slider of the inspector comes from it as before.
- **A test has a sentence.** `test "the hero walks" { … }` takes the place of `func test_the_hero_walks(): bool { … }`, and `assert` stands in front of what has to be so.

  | Before | Now |
  | --- | --- |
  | `func test_a_sum(): bool => total([]) == 0;` | `test "a sum" { assert total([]) == 0; }` |
  | `if coins != 1 { throw $"{coins} coins, not 1"; }` | `assert coins == 1;` |
  | `return true;` | nothing, or `return;` to leave early |

- **A web socket has new names.** `send_text(text)` and `send_bytes(data)` are both `send(value)`, `recv(timeout_ms)` is `await socket.receive()`, and with a limit `await socket.receive() within 5s`. `ping()` is gone, because pings are sent by themselves. `await` stands in front of `ws.connect`.

### New

- **`1 to 6` has the 6 in it.** `for i in 1 to 6`, `n in 1 to 6` and `list[1 to 3]` go up to the last value, and `1..6` ends in front of it as before. The check says where `to` would go one place too far, and where `1..n + 1` is `1 to n`.
- **The rules of a number are looked at while the game runs.** `current: int in 0 to max` may name other fields, and the range holds wherever somebody writes to it. When a function ends with a value outside of its range, the message names the object, the value and the line that wrote it. Parameters, results, variables and fields of components can have one, and scenes and prefabs are checked with them. A published game leaves this out and looks only at what comes from files.
- **A type can have another name.** `type Percent = int in 0 to 100;` takes its range along to everything that is declared with it.
- **`assert`** says what has to be so. A test or a program that finds it otherwise ends there and shows both sides of the comparison.

  ```hor
  test "three hits are enough" {
      let slime = Slime();
      for _ in 1 to 3 { slime.hit(); }
      assert slime.health == 0;
  }
  ```

- **A test can be given values.** `test "nothing gets lost" (coins: int in 0 to 40, people: int in 1 to 6) { … }` runs for every pair there is. Where there are more than 2,000 ways it runs for 200 of them, the ends of the ranges first. When one fails, the simplest that does is told with its values, and `hidl test --seed N` makes up the same ones again.
- **A function says what it needs and what it gives.** `requires price > 0` and `ensures result >= 0` stand in front of its body. The message shows the line of the call that was wrong. `invariant this.has_key when this.is_open;` beside the fields of a class, a behaviour, a struct or a component is so at any time. A published game leaves all of it out.

  ```hor
  func pay(price: int): int
      requires price > 0
      ensures result <= price
  {
      return min(price, this.gold);
  }
  ```

- **Web sockets.** `let socket = await ws.connect(address);` opens one, `socket.send(value)` sends a text, bytes or anything else as JSON, and `await socket.receive()` waits for the next message. A route `"WS /chat": socket => chat(socket)` of `http.serve` gets one for each client. A game can connect too, with `uses: [net]` in its `project.hor`.
- **A handler of `http.serve` may wait**, and a client that reads slowly no longer holds up the others.

### Better

- **A project may have any name,** such as `"Ada's Yard"`, `"Café Solstice"` or `"日本の庭"`. Its namespace and the program of `hidl build` get a plain word that is made from it, `AdasYard`, and `hidl new` and Hex make the same one. A project called `2048` gets `My2048` in place of `App2048`.
- **A script may be called `Settings.hor`.** It was left out in every folder without a word. Only `.hex/settings.hor`, the settings of the project, is no script.
- **`hidl check` says what it leaves out,** such as the scripts in a folder called `build`.
- **The check names the properties of a layout's part** when a name is near none of them, `'toggle' has no property 'weather'. It has label, state, …`, and it knows `switch`, `checkbox` and `select` of other toolkits.
- **`hidl test --message-format json` has what each test printed** in the line of that test, as `printed`. Until now it went to stderr, where nobody could tell which test it came from.
- **The debugger starts a single test.** `"test": "a sentence"` in the `launch` of `hidl dap`, or `hidl debug FILE --test "a sentence"`, runs it in place of `main`, with its whole project around it. A test with parameters gets the simplest values that make it fail.
- **A failed `assert` says where two long values differ,** such as `They differ at [371], 371 on the left and 5 on the right`. Both sides stand there behind `in`, `core.list.equal` and `core.map.equal` as well.
- **A breakpoint holds in every script of a project.** Until now it only did where the folder of the project had the name of its package.
- **`hidl test FILE` sees the whole project** of a script. Until now a test of a single script knew none of the others.
- **`hidl test --only "a sentence"` runs that test alone** if there is one with exactly this sentence, and not those too that go on behind it.
- **A script can be changed while it runs, whatever is in it.** Two functions without a name in one place, as in `foes.filter(foe => …)` and `foes.map(foe => …)`, stood in the way of every change and of every question of the debugger. A function that uses other variables around it than before is only refused if the running program still holds the one from before, and the message names its line.
- **A `var` that begins with a function can get another one,** `var change = n => n + 1` and later `change = n => n * 2`.
- **A program that reads from the terminal can be debugged.** `"input": "3\n4\n"` in the `launch` of `hidl dap` is what `read_line` gives, line by line, also after a step back.
- **The debugger says what a stretch of a game costs.** After `hidl/countCosts` the answers of `hidl/functionCosts` and `hidl/heatmap` have the calls, steps and allocations of every tick since then, for each function and each line.
- **A script that is not on the disk belongs to the project it would be in** when the debugger gets its `source`, so a line can be tried as a test without a file.
- **Every file that the debugger names can be opened.** `hidl/lastWrite`, `hidl/heatmap` and `hidl/functionCosts` gave paths within the project until now.
- **A question to the debugger in an extension** may call the functions of its scripts.
- **A variable that a save adds begins with its own value.** Next to others that begin with the same, or in between them, it could begin with a wrong one, or the program stopped with a fault inside of the machine.
- **`await` in front of the call of an `async func` makes no task** if what it calls leaves nothing behind that could go on by itself. It costs little more than any other call then, and a loop may do it as often as it likes.
- **The reference has every part of a layout,** and the library has what a list, a map, a text and a task can do.

## Release 17, 27 December 2026

### New

- **`pipeline3d.debug_view = culling`** shows what the renderer leaves out and why, over the image as it is. The other values show what their names say now, until now `lod`, `overdraw`, `normals`, `roughness_metallic` and `lighting` drew the same as `clusters`.
- **A meadow isn't the same everywhere.** `patch_size: 12` of a `PlantField3D` makes patches of tall green grass with shorter and drier grass between them. `patch_height` and `patch_color` say how much. At 0, which it is at first, the grass is as before.
- **Flowers stand in groups.** `patch_size` of a `PlantKind3D` is how far one group is from the next, and `patch_cover` how much of the ground lies in them. Each kind has its groups in other places.
- **Rock comes by itself where the ground is steep.** `slope_min: 35deg` of a `TerrainLayer3D` lays it on ground of the base that is steeper than that, and what is painted stays on top. A `PlantKind3D` has `slope_min` too, for stones and dry grass that stand on slopes alone.
- **A river digs its own bed.** A `River3D` cuts its bed into every terrain it flows through, over what somebody has sculpted, and the bed goes along when the river is moved. `bank_width` says how many metres the bank goes up over, and `carves_terrain: false` leaves the ground alone.
- **A river can be calm or wild.** `turbulence` of a `River3D` goes from 0, a smooth sheet, over 1, a usual brook, to 3, white water that breaks where it hardly goes down. A script can set it while the game runs.

## Release 16, 27 December 2026

### What a project has to change

- **The fields of `Environment3D` stand in groups.** What began with `fog_` stands in `fog: { … }`, and so do `sky`, `gi`, `exposure`, `bloom` and `grading`. The component `Weather` is gone, and its fields are the groups `wind` and `weather` of the `Environment3D`.

  | Before | Now |
  | --- | --- |
  | `sky: color`, `sky_color`, `sky_intensity` | `sky: { mode: color, color: …, intensity: … }` |
  | `gi: probes`, `gi_intensity` | `gi: { mode: probes, intensity: … }` |
  | `ambient`, `ambient_intensity` | `gi: { ambient_color: …, ambient_intensity: … }` |
  | `fog_density`, `fog_height`, `fog_falloff`, `fog_anisotropy`, `fog_color` | `fog: { density: …, height: …, falloff: …, anisotropy: …, color: … }` |
  | `exposure: manual`, `exposure_ev100` and the others with `exposure_` | `exposure: { mode: manual, ev100: …, bias: … }` |
  | `bloom: false`, `bloom_intensity`, `bloom_threshold` | `bloom: { intensity: 0 }`, `bloom: { intensity: …, threshold: … }` |
  | `tonemap`, `white_temperature`, `lift`, `gamma`, `gain`, `lut` and the others for colors | `grading: { tonemap: …, lift: … }` |
  | `Weather weather { wind: 0.4, wind_direction: 30deg, rain: 0.2 }` | `wind: { strength: 0.4, direction: 30deg }, weather: { rain: 0.2 }` |
  | the `fog` of the `Weather` | `fog: { density: … }` |

- **An `enum` has names alone.** Cases with values, as in `enum Order { wait, move(dx: float) }`, stand in a `union`, which they always could. The error offers to change the word.

- **`gi`, `exposure_bias`, `set_fog` and `set_bloom` of `pipeline3d` are gone.** A script writes `environment.gi.mode = probes;`, `environment.exposure.bias = 1;`, `environment.fog.density = 0.02;` and `environment.bloom.intensity = 0.3;`.

### New

- **`environment` is the `Environment3D` of the scene,** in every script and with the names that a scene writes. `let fog = environment.fog;` takes a group, and `tween(environment.fog.density, to: 0.4, time: 2s)` changes a value over time.

- **`EnvironmentVolume3D`** gives one place the fog, the exposure, the bloom and the color grading of a preset. Its shape is that of the `Collider3D` beside it.

- **`environment.blend_to(environments.storm, time: 20s)`** goes over to a preset, and an `await` in front waits for its end. `environments` has every file of the project that ends in `.environment.hor`, by its name.

- **The check and the editors know the presets.** In a file that ends in `.environment.hor` they offer the groups and their
  fields, explain them, format them and tell what no preset can have. `environment Storm: environments.rain { … }` builds on
  another preset and has everything from there that it doesn't say itself. A preset that builds on itself, also by way of
  others, is an error (T023).

- **`environment.time_of_day` is the hour of the scene,** 18.5 for half past six in the evening, and `day_length` how long a day takes. `environment.day_phase` is `night`, `dawn`, `day` or `dusk`, and `func on_day_phase(phase)` in a behaviour is called when another one begins. `sky.sun_color` and `sky.sun_intensity` say what color the sun of such a day has and how bright it is.

- **`grading.storm_response` says how much clouds and rain make the colors duller and cooler,** from 0 for not at all to 1. Without it the value is 0.5.

- **`Terrain3D` has `heights`,** the folder of a terrain that is sculpted, and `cell`, the metres from one height to the next.

- **A line of an instance changes one value of a group,** as in `environment.fog.density: 0.4`. The others stay as the prefab has them.

- **W018** tells of a `while true` in a behaviour in which nothing waits and that nothing ends. The game stands still in such a loop, and `await 1fr;` in it goes on in the next tick.

- **W019** tells of `this.coins += await this.count();`. The line reads the coins before the wait and sets them behind it, so what others add in between is lost. Wait first, as in `let more = await this.count(); this.coins += more;`.

- **W020** tells of what has no effect where it stands. An `Animator3D` needs a `Mesh3D` on the same entity, `wind` for particles needs some `drag`, `on_contact` needs something that can be touched, and a value with a `@when` counts only while that is so. The game runs with all of them and says nothing. A `River3D` without a `Path3D` is such a warning now too, and no mistake any more.

- **`@fixed` in front of a component says that nothing may move its entity.** `@fixed(is_wired) component PostLamp { is_wired: bool = true }` lets the check tell as T024 which script or body moves such a lamp all the same, by name and line.

- **Hover and the lists of an editor say the type that a variable has from its value,** `let half: float = 0.5 * 3;`. Where a
  value can be of several types they say none.

- **W009** also tells of lines behind `destroy(me); await 1s;`. The behaviour ends with the tick, so they never run.

- **A typed `;`, `}` or `,` formats what it ends** and nothing else of the file, so the caret stays where it is. Formatting a selection leaves the rest alone too.

- **More is told before a game runs.** A loop over a number, a place below 0 such as `items[-1]`, a value behind a `return` in a hook, a field from 0 to 1 with another number, and `if items { … }` with a list say what to write in their place. So do values with which a line stops every time, such as `5 / 0`, `random.int(5, 1)` or `input.rebind(jump, "Spcae")`. A number that a field doesn't take is told in a script as it is in a scene, as in `me.camera.vignette = 2;`, where `vignette` goes from 0 to 1.

- **Calls through an entity are checked like all others.** `scene.Door.door.knock("a", 2)`, `contact.entity.door.knock()` and the same on a `prefabs.door` as a type say which values the function takes. What such a call gives has its type as well.

- **`world.all(Door)` for a behaviour is an error.** Only a `component` is found by its kind, and the message says to give the entities a tag and to write `world.query(door)`.

- **Nobody can keep what a function doesn't give.** `let a = this.show();` is an error if `show` gives nothing back. `a` was `null` before, also where `int` stood beside it.

- **A `thread func` that needs an object is an error, and one that waits for a time.** It gets copies of values, and nobody copies an object. So `this` and `base` in it, a parameter such as `door: Door` and a result that is an object are told (C001), and `await 5ms` as well (C003). All of them passed the check and stopped the game. Give it the values it needs, as in `await this.far(this.width)`.

- **A task tells what it doesn't have.** `t.done` and `t.cancel()` passed the check and stopped the script. The message says how it is written here, `!t.running` and `t.stop()`.

- **`input.rebind` for an action that has no such button is an error.** `look_x` and `pointer_x` follow the mouse, and `way: minus` needs an action with two ways. Both stopped the script before.

- **`hidl check` tells of every file with data that nobody can read.** It passed over a map, a sheet, a list of clips or a rig with a missing bracket and said that nothing is wrong.

- **The grammar for Tree-sitter reads the language as it is now,** with behaviours, scenes and layouts. The one before had the language of a year ago.

## Release 15, 26 December 2026

### What a project has to change

- **A task has `running`, `paused` and `stop()`.** They take the place of `done`, `cancel()`, `detach()` and `deliver_after()`. Where a script asked `job.done`, it asks `!job.running`.

- **A layout says `if` where it said `when`,** as in `if scene.Hero.purse.lives == 1 { color: 0xff6b5e }`, and `else { … }` behind it has what counts otherwise. `when` is a word of scripts now and does something else there.

### New

- **`async func` goes on beside its caller.** It begins at the call and gives a `Task`, which can be paused, stopped and waited for. Tweens, times and everything else that it began stand still with it.

  ```hor
  on ready {
      let tea = this.boil("tea");
      println("Meanwhile I lay the table.");
      println($"I drink {await tea}.");
  }

  async func boil(what: text): text {
      println($"The {what} is on.");
      await 3s;
      what
  }
  ```

- **`once` and `when` remember what they did.** `once` runs the first time that its condition is true, and `when` each time that it becomes true. A `once func` runs at its first call and gives the later ones what came out then, a `once async func` the same task, and `reset()` behind its name lets it run again.

  ```hor
  on tick(dt) {
      once this.distance < 20 { println("Who are you?"); }
      when this.distance < 5 { println("Stand back!"); }
  }
  ```

- **`on change` runs when a variable gets another value,** behind each assignment that changes it, whoever makes it. A variable without such a hook costs nothing.

  ```hor
  on change health(old) { println($"{old} becomes {this.health}."); }
  ```

- **`cutscene.play` plays an `async func` as a cutscene.** It takes the controls from the player meanwhile and gives them back however it ends. `show(fade: 800ms)` of a camera goes over to it, in 2D and in 3D, and `look_at` of a `Camera3D` follows somebody.

  ```hor
  on ready { cutscene.play(this.arrival(), skip: confirm, letterbox: true); }

  async func arrival() {
      await scene.Eye.camera.show(fade: 800ms);
      await 2s;
  }
  ```

- **A test can play a scene.** With `@scene(scenes.Main)` in front of it, it runs there without a window. `input.press` and `input.release` do what a player does, and `await 1s` is a second of the game, run as fast as the computer can. `hidl new --2d` begins with such a test.

  ```hor
  @scene(scenes.Main)
  func test_the_hero_walks(): bool {
      let before = scene.Hero.position.x;
      input.press(move_x);
      await 1s;
      scene.Hero.position.x > before
  }
  ```

- **A test ends after 60 seconds** and says the line it was on. `run: { test_limit: 90s }` in `project.hor` gives all of them more.
- **A mistake in one member of a class leaves the others alone.** While somebody types a function, the rest of the class keeps its names, colors and hints.
- **Behind the name of an argument the editor offers values.** In `spawn(prefabs.guard, at: red.` it lists what `red` has. It offered only types there before and could put one of them in place of `red`.
- **A figure finds its path in 3D.** A `NavMesh3D` makes the ground, and `await me.agent.move_to(place)` of a `NavMeshAgent3D` takes somebody there, around walls and around each other. The check warns of an agent in a scene without a `NavMesh3D`.
- **A figure walks by itself.** A `Locomotion3D` picks the clips that go with its `CharacterBody3D`, keeps its balance and carries out orders, as in `await me.walk.walk_to(scene.Door, facing: hero)`.
- **A clip has events.** `await guard.animator.animation_event("arm_up")` waits for the event with that name, which stands with its time in the list beside the model. A `Locomotion3D` has the same for its model, and `on_animation_event(name)` is called each time one comes.
- **Things break.** A block or a model with a `Breakable3D` beside it breaks into chunks when something hits it hard enough. Its `surface` says how, into lumps, splinters or shards. `on_break(impact)` tells a script of it, `shatter()` breaks it, and `physics3d.explode(place, radius: 6, impulse: 6000)` is an explosion.
- **A camera has a lens, and a scene its colors.** `Camera3D` has `focal_length`, `aperture` with `focus_distance` and `bokeh_blades`, `motion_blur`, `vignette`, `chromatic_aberration` and dirt on the lens. `Environment3D` has `lift`, `gamma`, `gain`, `saturation`, `contrast`, a `lut` from a `.cube` file, and how fast the exposure follows. All of them can be changed while the game runs.
- **More words of other engines are answered.** `AddExplosionForce`, `SetDestination`, `SetTrigger`, `Timeline`, `CinemachineCamera`, `every(1s) { }` and `yield return` get the form that HIDL has for it.
- **W015** warns of a hook that sets its own variable behind an `await`, and **W016** of one for a list that nothing sets.
- **W017** offers `once` or `when` for a `bool` that only remembers whether something ran, as in `if !this.played { this.played = true; … }`.
- **W014** warns of a `once` or a `when` that has one memory for all items of a loop.
- **W013** warns of a function that waits and is begun again in every tick.

## Release 14, 26 December 2026

### What a project has to change

- **Fields and components have the names that other engines use.** The table below has all of them. The check names the new word when it finds the old one, and nothing reads the old ones any more.
- **The angle of a light goes from its axis to its edge.** `outer_angle` of a `Light2D` is half of what `aperture` was, the same as for a `SpotLight3D`.
- **`ground_offset` of a `PlantKind3D` is a height above the ground.** What was `sink: 0.1` is `ground_offset: -0.1`.
- **A scene and a prefab begin with a line such as `scene 3d` or `prefab 2d`,** without braces around everything.
- **An entity has several tags:** `tags: [player, hero]` in place of `tag: player`.
- **`private` counts everywhere.** Only the class itself can use what it keeps private. What another script needs is written below `public:`. Fields that the Inspector shows and functions that the engine calls don't need it.
- **A component stays the one it is.** `me.health = …` is refused, because the engine lost the component that way. Set its fields, as in `me.health.current = 3`.
- **`null` is an error in every mode where a value has to be there,** and a map may have nothing for a key. Ask with `if x != null`, or give a value for that case with `??`.
- **A value in a scene has the type of its field.** An `int` has no fraction, the path of a file has quotes, and layers are a list.
- **`wait` is gone.** `await 1s` waits, and in `race` and `all` a time stands alone, as in `race(jump(), 2s)`.
- **`core.list.sum(numbers)` is `numbers.sum()`, and `core.text.fixed` is `core.text.to_fixed`.**
- **`entry_scene` is the path of a file,** as in `"scenes/Main.scene.hor"`.
- **W001 to W003 are T021 to T023,** because they are errors. Hints about speed have the codes S001 to S007, and a project sets how loud each hint and warning is.
- `states` of a project is `snapshots`.

| | Before | Now |
| --- | --- | --- |
| Types | `NaniteMesh3D`, `Ground3D`, `GroundLayer3D`, `StepSound3D`, `WorldEnvironment3D`, `Strike2D` | `Mesh3D`, `Terrain3D`, `TerrainLayer3D`, `FootstepSound3D`, `Environment3D`, `HitInfo2D` |
| Everywhere | `made_of` | `surface` |
| An entity | `at` | `position` |
| `Pose` | `at` | `position` |
| `Pose3D` | `at` | `position` |
| `Transform3D` | `at` | `position` |
| `Camera2D` | `at`, `place`, `project` | `position`, `screen_to_world`, `world_to_screen` |
| `Camera3D` | `project`, `ray` | `world_to_screen`, `screen_to_ray` |
| `input` | `down` | `held` |
| `Light2D` | `radius`, `reach`, `aperture` | `range`, `shadow_distance`, `outer_angle` |
| `RigidBody2D` | `push`, `stops_flush`, `passes_one_way` | `apply_impulse`, `character_contacts`, `ignore_one_way` |
| `RigidBody3D` | `push`, `weight` | `apply_impulse`, `total_mass` |
| `Hitbox2D` | `hit` | `on_hit` |
| `Hurtbox2D` | `hurt` | `on_hurt` |
| `Ragdoll3D` | `limp`, `push`, `muscles`, `tone`, `tone_fade`, `most_spin`, `brace` | `active`, `apply_impulse`, `motor_strength`, `settle_strength`, `settle_time`, `max_angular_velocity`, `brace_strength` |
| `Animator3D` | `travel`, `blend_share`, `play_on`, `stop_on`, `turn`, `reach`, `release` | `root_motion_delta`, `blend_weight`, `play_layer`, `stop_layer`, `rotate_bone`, `ik_to`, `release_bone` |
| Arguments of `Animator3D` | `in_step` of `play`, `share` of `look_at`, `share` of `ik_to` | `sync`, `weight`, `ik_weight` |
| `ParticleEmitter2D` | `maximum` | `max_particles` |
| `ParticleEmitter3D` | `maximum`, `turn`, `warm`, `look`, `lands` | `max_particles`, `max_spin_speed`, `prewarm`, `sprite`, `collision` |
| `GroundUnder` | `share` | `weight` |
| `PlantField3D` | `reach`, `full`, `root`, `tip` | `draw_distance`, `full_density_distance`, `root_color`, `tip_color` |
| `PlantKind3D` | `reach`, `share`, `sink`, `lean`, `thins_out` | `draw_distance`, `weight`, `ground_offset`, `random_tilt`, `scales_with_quality` |
| `TerrainLayer3D` | `metres` | `tile_size` |
| `Environment3D` | `detail_error`, `detail_distance` | `lod_error`, `lod_distance` |
| `AudioSource3D` | `walls`, `echo` | `occlusion`, `reverb` |
| `FootPlacement3D` | `reach`, `tilt` | `max_offset`, `slope_weight` |
| `CharacterBody3D` | `skin` | `skin_width` |
| `FootstepSound3D` | `ground` | `surface` |
| `water3d` | `surface` | `surface_height` |
| `PrototypeBlock3D` | `collide` | `collision` |
| `Joint3D` | `collide` | `collision` |
| Functions of a script | `on_limp` | `on_ragdoll` |

### New

- `throw "The list is empty";` makes a function fail, and `try { … } catch (error) { … }` goes on with the reason. Hover and completion say what a function can throw, and the debugger can stop at it.
- Calls that wait run beside each other, and `race` and `all` take them.
- `Path3D` is a curve through a scene, and a river flows along it.
- A script asks for every component of a kind with `world.all(SpawnPoint)`. A component can be a marker with an icon in Hex, and a scene can ask for one.
- A program for the command line runs until it is over, and has up to 4 GB of memory.
- `hidl run` takes over what is saved while a game is played.
- `hidl new` makes a program, a 2D game or a 3D game with a test.

### Better

- The check refuses every scene and prefab that the game refuses, with the same words.
- The check warns of a value that nothing takes, of a variable that nobody reads, of a line that is never reached, of a button that no script listens to and of a camera that follows nobody.
- What people write from habit with Unity, Godot, C#, JavaScript or Python is answered with what HIDL says.
- What the library gives has a type, so autocomplete knows `answer.status` and the check refuses `answer.stats`.
- A test that fails shows both sides of what was wrong.
- The formatter breaks lines that are too long.

## Release 13, 26 December 2026

### What a project has to change

- **The wind belongs to the weather.** `wind_strength` and `wind_direction` are gone from the environment of a world. Add a `Weather` to the scene and set its wind there.
- **Leave out a mass or a friction that was only a guess.** The engine works both out from the size of a body and from `made_of`. A number in the scene still counts first, and `null` goes back to what the engine works out.
- **A strict script is asked about `null` wherever a value has to be there:** in a sum, an index, an argument, a result, a loop and a condition. Ask for it with `if x != null` or give a value for that case with `??`.
- **Units and names of layouts are no types any more.** A parameter of the type `s`, `ms`, `px`, `stack` or `label` is refused. Use `duration` for a time and `length` for a length in a layout.
- **A list isn't added to with a plus.** Write `core.list.concat(a, b)`, or `push` for one item.
- **A map has text as its key.** `map<int, text>` passed the check before and failed at the first write. It is refused now.
- **`hidl migrate` is gone.** Nothing is written in the oldest form of HIDL any more.
- Compiled files have a new version, so build a program again. A replay that was recorded with another build can take another course, and `hidl replay verify` says so.

### New

- Scenes and scripts know the weather with wind, rain, snow, mist, thunder and lightning, lakes and pools (`Water3D`) and rivers (`River3D`). `on_water` tells a script what falls into the water or comes out of it.
- `made_of` says what a collider, a material, a block or a painted layer consists of. A hit, a contact and the ground below a character tell it to scripts.
- `match` as a statement ends with its brace, as `if` does. The semicolon behind it isn't needed.
- Maps and comparisons take the name of an enum case alone, as in `{ door: Up }`, as lists did before.
- `@range` takes numbers with a point.
- `title_bar` and `button` can hold other parts in a layout.
- `Entity` is a type in 2D games too.
- `hidl build -o name` adds `.exe` on Windows.
- W006 warns of a printed text that has the name of a value in braces and no `$` in front of it.

### Better

- `hidl check` links the scripts of a project once and uses all cores.
- Many mistakes that only showed while the game ran are found by the check: a case that an enum doesn't have, a value of the wrong type for a field of a component, a misspelled annotation, a function that waits and is called outside of a function.
- A fault says which values don't go together. Many habits of other languages are answered with the way HIDL writes them.
- Functions that wait go on after a save, also when classes, structs or enums were added, moved or taken out.
- Seconds are a `duration` wherever one is wanted.
- The scripts keep their autocomplete while somebody writes in `project.hor`. Dependencies, lints, types, enum cases and imports are offered where they fit.
- The formatter leaves block comments where they were written.
- A settings or data file that has lost its last bracket is read when its lines say where everything belongs.

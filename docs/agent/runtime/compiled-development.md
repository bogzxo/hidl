# Compiled code in development

Status: design, 22 December 2026. The sections say what will hold, and the
last one what is done.

Scripts run as machine code while they are being developed, and everything
the debugger can do keeps working with the results the VM gives. The VM stays
the reference: it runs what is being looked at, and compiled code runs the
rest.

## The idea

Bytecode has exactly one instruction for each MIR instruction and terminator,
in the same order. Compiled code comes from the same MIR. So for every place
where compiled code can stop, the compiler knows which bytecode instruction
that is and which register holds which value.

**An exit** uses this. It is a piece of cold code behind a place where
compiled code can stop. It hands over the function, the instruction and the
values that are still needed, and returns to its caller with a status. Every
caller already tests that status. In development it then takes its own exit,
at the instruction that made the call. When the outermost compiled frame has
returned, the VM has every frame it would have had, and goes on from there.

Exits replace four separate mechanisms:

- **Faults.** The exit is in front of the faulting instruction. The VM runs
  it again and raises the fault itself, with its own message, line, trace,
  registers and `try` handling. The value of a faulted expression can still
  be replaced. When a helper or a host call has already done something, the
  exit carries its reason and the VM raises that without running it again.
- **Pause and breakpoints in a running function.** See safe points.
- **Suspension.** A call that waits turns into frames, and the VM suspends
  them as it does today.
- **Instructions without machine code.** The function can compile up to such
  an instruction and leave there, where today it does not compile at all.

A function that left continues in the VM until it returns, and its next call
is compiled again. A routine that waits in a loop never returns, so such a
function has ways back into its middle. See waiting.

Release was to keep its short fault paths, so that an image does not grow. It
has the same exits today, see Release below.

## Safe points and the step count

The VM counts one step for each instruction. Development builds stop at a
limit, and the debugger names a place in a tick by its step. Compiled code
keeps the same number: each block adds its length, and an exit adds the
instructions before it.

At every loop edge the count is compared with a limit in the context. The
limit is normally the step budget. Another thread that wants to pause or cancel the
script lowers it. One comparison covers the budget, cancellation, pausing and
a new breakpoint. In all these cases the exit is taken and the VM finds out
which one it was, so the budget ends at the same instruction as today.

## What runs where

A call is compiled unless one of these is true:

- the function has a breakpoint or a logpoint;
- the user steps into it, or a data breakpoint is set anywhere;
- time travel is running through a past tick to find its steps;
- there is no code for this version of the function yet.

The test is one flag for each function, looked up where the VM asks today.
Compiled code that calls such a function goes through the VM. Changing the
flags lowers the limit, so that running code leaves at its next safe point.

Stepping over a call runs it compiled. Continue no longer runs one
instruction at a time. The step trace and the costs of a tick, which are
written down at every instruction today, are made when someone asks for them,
by running the tick again from its snapshot.

## Hot reload

The code of a tier belongs to one program. After a reload the VM runs the new
program at once, and a thread compiles it. The tier is exchanged between two
ticks. When it is exchanged cannot be observed, because both give the same
results. A function is only compiled again if its MIR changed or something it
relies on did, such as the fields of a class or the types of a callee.

A reload keeps the types. It lost them so far because the replacement was
compiled with the default typing mode instead of the one the program was
compiled with. That is a fault to fix, not a limit of the design.

Starting a program works the same way: the VM begins, the code follows a few
milliseconds later.

## Counters and heat

Line counts come from the bytecode instruction counts, and those follow from
how often each block ran. A second version of the code counts blocks. It is
made when the counters are turned on. Until it exists the VM counts. The game
host only turns them on while somebody looks at the heat.

## Time travel

Snapshots are taken between ticks and contain nothing of compiled code.
Effects pass through the same host calls. A tier stays with the VM when a
snapshot is restored. Recording runs compiled, going to a step inside a past
tick runs in the VM.

## What it may cost

Compiled development code may take 10 % longer than Release code of the same
functions, apart from inlining and specialisation, which development leaves
out because a reload has to replace the callee. The benchmark reports both.

Exits make the code larger. Compiling happens on another thread, so the limit
there is memory and not time.

## Proof

One test runs programs and debug sessions twice, in the VM and compiled, and
compares the values, the canonical bytes of the heap, the output, the
faults with their frames and registers, the step count, the line counts and
every message of the debugger. It also leaves compiled code at every exit
once, by lowering the limit to each step in turn, and requires the same
end.

## Order

1. Exits for faults, the step count and safe points. Compiled code is
   allowed in development.
2. Types through a reload, a thread that compiles, the game host and
   `hidl run` use it by default.
3. The debugger: breakpoints for each function, pause, stepping over compiled
   calls.
4. Counters.
5. Exits for waiting and for instructions without machine code.
6. The debugger in a game that runs, see [the debugger](dap.md#a-game-that-runs).

Constructors, the calls of behaviours and the game-style benchmarks follow
the first two, because they decide how much of a real game is compiled.

## Done

**Exits, step count and budget (1).** Every profile installs compiled code,
from the JIT or from an image. Every fault, an exhausted
budget and a cancelled script leave through an exit. All instructions between
two effects share one, at the first of them, and the interpreter runs the
pure ones again.

The count is compared with the budget at the start of a function, at loop
edges and after calls. Each comparison allows for all the steps up to the
next one, so compiled code leaves a little early and the interpreter stops at
the exact instruction. A function without loops and without calls to unknown
code does not compare. Its callers allow for its steps.

Cancelling still has a flag of its own at loop edges.

**Compiling meanwhile (2).** `Vm::compile_with` takes a compiler. The first
call after the program changed starts it on its own thread, and every call
until it is done looks whether the code is there. A reload compiles again, a
restored checkpoint of the same program keeps its code. The last user of
replaced code unmaps it. `hidl run` waits at most 20 ms for the code before
the script starts, because a script that is one long loop never makes another
call. `hidl run --code interpreted` stays interpreted.

The game host does the same for every game started from its sources on a
desktop. Recording the history no longer counts lines. Lines are counted from
the moment somebody asks for the heat until nobody asked for five seconds. The
line that moved an entity is found by running the one tick again with counters.

**Types through a reload (2).** A program remembers how strictly it
was checked, and its replacement is checked the same way.

**What a script asks its host (3).** `me.body.velocity`, `input.axis(move_x)`
and `clamp(x, 0.0, 1.0)` have no types the compiler could rely on. Each of
their instructions was a call of the interpreter's rules, so a character
controller was slower compiled than in the VM. Now:

- A function that is rejected for its missing types gets a second try. Values
  without a type stay in registers of the VM, and the rest is compiled. This
  is only done if the function reads, writes and calls such values. One that
  calculates with them stays in the VM.
- Instructions that only pass a value along to the next one are one *route*
  (`routes.rs` in `hidl-native`): fields read one after the other, then a
  write, a call or an entry of a map, then a check of the type. Compiled code
  goes the plain ones itself (`backend/named.rs`): the table of known objects
  has the slots of anything a script went through before, with or without a
  class. Whatever is not as expected on the way starts the route again in one
  call of a helper, which writes a typed result straight into the words
  compiled code reads, and notes what it found for the next time.
- A write by name that puts a plain value over one of the same type needs no
  helper either. The host still hears of it. The same bits again are no change.
- Every read of a route remembers the slot and the address of the name it
  found there (`vm/routes.rs`, `Hint`). A heap keeps each name once and in
  place, so one comparison of addresses is enough, until the heap goes back to
  a snapshot. Then the text is compared again.
- A method at the end of a route is called directly when at most six classes
  have one of that name. Compiled code compares the class of the instance with
  each of them. An instance with a method of its own has no class there.
  A typed call of a method that others override is made the same way, with the
  classes that inherit from the declared one.
- A method that only returns a field, or an entry of a map with a default for
  a missing one, is read without calling it (`getters.rs`). Its steps count.
  Maps of plain values are in the table as well, with the type that all their
  entries have.

Two things keep a check from being made twice. A value checked once keeps its
type in every block behind that check. And a function that is only entered
through a closure, such as a `fixed_tick(dt)`, takes its parameters with the
type it checks them to have (`expected` and `enclosed` in `plan.rs`). Called
with anything else, it runs in the interpreter, which reports the same fault
as before. The host enters such a function without copying the program or the
object the closure holds.

A route can stop before its act, during it or behind it. Before it nothing
happened, so it starts again in the interpreter. Behind it the interpreter
gets the value the call gave and goes on with the check.

**Constructors (3).** The compiler writes a class as one function that fills a
new object field by field, by name and through boxes, and makes a closure for
each method. If a constructor does nothing else, compiled code works out all
values first and one call of a helper makes the whole instance (`making.rs`).
The order in memory is the one of the interpreter. Until that call nothing has
happened, so anything that fails before it starts the constructor again there.
Fields that read an earlier field, lists and maps as first values and loops
leave the constructor to the interpreter. The parameters are taken with the
types the constructor checks. A call that may pass anything else goes through
the interpreter's rules, so it fails with the same reason and line.

**What game logic does most (3).** Five suites of `hidl-bench` are small games
with twins in Rust: particles, a path search, enemies with states, a tile world
and a battle of rounds. They showed what was missing:

- `sqrt`, `clamp` and the other math functions of the host are calculated in
  place (`backend/math.rs`, `docs/agent/runtime/bindings.md`).
- A method that uses the parameters of its class kept them behind its closure,
  and each call looked them up. A table of sixteen entries in the context now
  remembers where the last ones are. It is empty after everything that may move
  or exchange them.
- Cases of enums without fields, records and instances that a field or a list
  holds are read through the table of known objects, with one comparison.
- `worth_it` in `plan.rs` decides whether a function with untyped values is
  compiled. It weighs instructions by the loops they are in, because one typed
  loop outweighs many boxes around it.
- The `Joins` pass (`docs/agent/language/mir.md`) made the interpreter faster
  as well, by up to a third.

Open, in the order of what they would bring:

- `push` and `pop` go through a helper, which is most of the path search.
- Writing a case with fields makes a new object, which is a third of the battle.
- A class with a parameter of a struct type, `Fighter(strength: Stats)`, is made
  by the interpreter.

A case of an enum without fields exists once per heap (`SharedCase`,
`Heap::share_case`), so compiled code stores its handle without a call. The
handles belong to the heap's state: a rewind takes them along, a collection
keeps them, and a reload that renumbers the cases makes new ones. No line is
billed for the one allocation. A case with fields is read in place through the
table of known objects, one branch per case, and compiled code may copy it where
the interpreter shares it. So two cases are compared by what they hold, never by
which object they are.

The host only copies what somebody touched. `Heap::written` gives the number
of the last write to an object. If it is still the one the host saw last, no
script wrote to the object, and nothing is compared or copied. Instances of
classes have no such number, because compiled code writes to them directly.

**The debugger (4).** A program with debug symbols compiles the same functions
as one without. The Debug profile runs the three passes that write down what one
instruction is about (`ShapeLowering`, `Guards`, `DirectHostCalls`), and none
that moves or joins them, so a variable can still be changed by hand. That
makes its compiled code about as fast as that of Dev, except that a local record
stays an allocation. Its exits also keep the variables that are visible where they
leave, which come from a static table of the bytecode (`Symbols::of`), so the
VM and compiled code show the same ones. An image has no symbols, so such a
program refuses one.

`Vm::debug_observe` takes an observer and what it wants to see: the functions
it looks at, a depth of the call stack and a number of instructions to pause
at. It is called before each instruction of those functions, which the VM
runs. Compiled code tests at a call whether the callee is one of them. The rest
runs compiled. Another thread sets a flag to pause a run, and loops of programs
with symbols test it where they jump back.

In `hidl-debug`, `Stops` is that observer and decides where the session stops,
and `run.rs` starts and continues the script. These run every instruction in
the VM: stepping into a call, data breakpoints, and an entry that was changed by
hand (`setVariable`, `hidl/patch`) or that has no snapshot to start again
from. Everything else runs compiled between the functions with breakpoints:

- `stepBack` runs compiled to 4,096 instructions before the current one and goes
  line by line from there. If it finds no line, it starts eight times as far
  back.
- `hidl/timeline`, `hidl/heatmap` and `hidl/functionCosts` need to know what
  every instruction did. A second machine runs the entry again from its
  snapshot when one of them is asked for, up to where the session is, and goes
  on from there the next time (`record.rs`). This takes about 50 ms for a
  million instructions and ends at the four million that are kept.

`tests/compiled.rs` in `hidl-debug` runs random sessions twice and compares
every message. A session with a breakpoint whose condition holds in the last
of 300 calls stops after 2 ms instead of 370 ms, 8 million instructions into
the script. A breakpoint in the innermost loop still costs what its condition
costs, about 1 us each time.

Two things look different from before. A variable is shown from where it is
assigned to where it goes out of scope, no longer with the value of the
iteration before. And the function objects the machine makes for named
functions no longer count as allocations of the line that first used one.

**Counters (4).** `Vm::enable_counters` switches to code that adds one to a
number at the start of each block (`Counters`, `count_block` in `backend.rs`).
A thread makes that code the first time (`NativeCompiler::compile_counting`),
and it stays with the machine next to the code that does not count. What the
interpreter runs is counted there as before, and an answer puts both together.

- An exit in the middle of a block takes the one away again and counts the
  instructions that ran one by one (`Vm::leave_block`). The interpreter counts
  what it goes on with.
- A loop over whole vectors adds its rounds at its end. A method that is read
  without calling it counts the blocks it would have gone through.
- Compiled code may not make an object the interpreter makes, or make it twice.
  So the instructions it does itself count as one allocation each time they
  run, and only what the interpreter does for compiled code is measured.

This takes 6 to 13 % longer than code that does not count in the five small
games of `hidl-bench`, and up to 57 % in a loop that does little but branch
(`enum_switch`, `--dev --count`). A tier test that
runs in Dev or Debug also runs with counters, and compares every instruction's
executions and allocations with those of the interpreter after each call.

The heat of the debugger is another one. It counts how often a line was entered
from another one, which only the machine that follows every instruction knows.

**Other threads.** A `thread func` and the function of a `par map` run
in the code of the machine that gives the work (`WorkerPool::set_native`). The
tier is shared, everything it works on belongs to the worker's own machine. A
machine starts each task with nothing, so it runs the initializers the function
may read from, and no others (`vm/reach.rs`). A fault in a task fails the task,
and one in `par map` is the fault of the caller at that place.

**Waiting (5).** A function that may wait compiles, and so does everything that
calls it.

- `await` of a time, `try` and starting a task belong to the interpreter. The function compiles up to them and hands its frame over there
  (`leaves.rs`). It has a body of its own for that, which ends at such an
  instruction and reads all the interpreter still needs. A function that gets
  there on every call has nothing to gain and stays in the interpreter.
- `await` of anything else is an instruction like others. It hands the frame
  over only for a task or a token of the host, and goes on with every other
  value.
- What a call left behind when it waits is put aside by the interpreter that
  runs below the compiled code, with every frame up to there.
- What handed its frame over has *ways back* (`joins.rs`), at most eight in a
  function. One is behind each `await` in a loop, one at the head of a loop the
  interpreter may be in after a wait. The rest of the function from there on is
  a function of its own. It takes the values that are still needed from the
  registers, and where a value may come from before the way in or from the last
  round, the block gets a parameter for it. Instructions, homes and counts are
  those of the original. The VM looks for a way when it goes on after a wait and
  at every loop edge. There is none for less than four instructions without a
  loop and without a call, because the interpreter has done those before compiled
  code is reached. Going there and back allocates nothing. A way that keeps
  handing the frame back at once is left out for a while. A frame with a
  breakpoint or one that is stepped through takes no way back.

`tiers/exits.rs` in `hidl-aot` compares the frames, registers, steps and
faults of both, and runs each program with every budget from one step to
enough. `tiers/routes.rs` does the same for routes, with hosts that fail, give
other types or change what the script holds. In `tiers/named.rs` the host changes
everything on a way that compiled code knows already. `tiers/making.rs` compares
the instances, with every budget and with heaps that are too full.
`tiers/waits.rs` compares every wait of a call, the frames put aside and what
runs after it, and checks that the ways back are taken. The other tests of the tiers run in Dev and Debug as well.

**Release.** Without exits everything that waits stayed in the interpreter, and
a routine of a game ran five times slower in Release than in development
(`game_watch`). Code without exits was also no faster where the types are not
known, because a run of member reads had to be split at every fault. So Release
has the exits as well, and what it leaves out is the budget:

- Its code neither counts instructions nor looks at a limit
  (`ModulePlan::steps`). The number does not travel through the calls either.
- A way back into a function counts for itself, with a guess for each call. The
  VM asks how far it went before it takes that way again.
- With counters it gets the code that counts, as in development.

**One hook of all entities.** A game calls `fixed_tick` of every entity, and
getting from the host into compiled code and back cost several times what a
small hook does. `Vm::call_lifecycle_each` takes the whole list. Compiled code
runs one instance after the other with one context (`rt/hooks.rs`), and what
leads from an instance to its function and its captured values is noted once
(`vm/hooks.rs`). That can be kept because no compiled function captures a value
that a script changes. The rows are made again when the code, the timeline or a
captured value changed, the last by a debugger or a host.

A small hook mostly waits for memory: from the instance to its world, to `me`
and to a component, each of which says where the next one is. A row also notes
where all of that lies (`rt/ahead.rs`), and the loop has the processor fetch it
two instances ahead. These addresses are hints that nothing is read through, so
one that is no longer right does no harm.

It ends early with a call that waits or fails, and the host goes on behind it.
An instance that cannot be noted, that has no code or for which the budget may
not be enough gets the call it always got. With counters or a debugger every
call is one of its own. `tiers/hooks.rs` compares both ways on every machine,
with instances that end, faults, waits, a step back in time and every kind of
budget.

**Copying between the world and the scripts.** Scripts see an entity through
heap objects, its views. The host copies the world into them before the hooks
and what scripts wrote back after them, and looks only at what somebody
changed. The heap keeps a list of the watched objects that were written
(`Heap::watch`, `Heap::take_touched`), and writing the same bits again is no
change. The scene gives an entity another number whenever its own pose or a
component may have changed (`World::changed`). A component whose updates
change nothing says so with `Component::stays_as_it_is`. One that says so and
is wrong would show scripts an old value.

Whatever makes the lists doubtful empties them: a rewind, a reload, entities
that come or go. Then the next tick looks at everything. A host with
`look_at_everything(true)` does that in every tick, and the tests compare with
it (`copying_what_changed_is_the_same_as_copying_everything`, and the debugger
that stops anywhere). In a debug build the host also compares everything it
skips. `a_component_that_says_it_stays_as_it_is_does` goes through the
registry, so a new component is covered.

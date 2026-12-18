# MurkaPL Language Specification — Draft v0.1

Status: **draft**, owned by the architect. Part I is the language and Part II is the bytecode VM.
Code lives in `engine/crates/murka-lang` (see `docs/ARCHITECTURE.md`).

> **Engine API: `docs/engine-api.md`** (based on the user's examples and decisions E1–E11). Concrete engine names in this document (`self.x`, `input.touching()`,
> `load(...)`, `Sprite`, ...) are **illustrative**; `engine-api.md` wins where they differ. Only the
> *mechanism* for exposing engine functions and objects to the VM (section 24) is a design decision
> here. The engine API needs some **language changes** (optional `self`, `global`, event handler
> declarations, `wait`, camelCase core names, calls without `()`, ...). Those of milestone M4.5
> (part A: camelCase core names, statement-level calls, multi-value lists, `.smooth`, event
> handler declarations, keywords after `.`, `global`, `static` unreserved; part B: the project
> index, known object and sound names, optional `self`, the host's default base class,
> class-body property lines, callbacks that never hide built-ins) and of milestone M4.6 (fibers
> and `wait`, §21.4) are implemented and described in the sections below; so are the range checks
> (M5) and the language changes of **M16** (`docs/m16.md`: Unicode names, calls without
> parentheses, handlers without `func`, `every` timers, bare `body.shape` words; section 16.1). No
> part of the language or VM depends on specific API names.

User decisions reflected in this spec (see `docs/ARCHITECTURE.md` §20.2): 0-based indexing,
`import` binds a module object (plus `from ... import`), objects are created with `Player()`,
Lua-style truthiness, `#` comments, required `then`/`do`, ASCII-only identifiers in v0.1 (letters
of any language since M16, §2.2), uncaught errors stop editor runs but are logged and skipped in exported games, script
timeout 5 s in editor runs and off in exported games, script source shipped in v1 exports.

Design goals, in priority order:

1. Easy for beginners writing games on a phone: few concepts, readable keywords, clear errors with
   `file:line`.
2. Predictable semantics. No implicit conversions except int-to-float widening. No surprising
   scoping.
3. Simple to implement and test. The VM does not depend on the text syntax: visual scripts will
   compile to the same AST and bytecode.
4. Fast enough for 2D games on 32-bit ARM phones.

---

# Part I — Language

## 1. Source files

- Extensions: **`.murka`** and **`.mpl`**. They are fully equivalent and can be mixed in one
  project. The "new project" setting only chooses the extension for newly created files.
- Encoding: UTF-8. A leading BOM is ignored. Line endings: LF or CRLF.
- Each file is a **module** (section 13).

## 2. Lexical structure

### 2.1 Comments

```
# line comment, runs to end of line
x = 1  # trailing comment
```

There are no block comments in v0.1. `##` is reserved for doc comments (the tooling may show them
later; the compiler treats them as normal comments).

### 2.2 Identifiers

A name starts with a **letter of any language** or `_` and goes on with letters, ASCII digits
`0-9` and `_` (M16, answer 112a, `docs/m16.md` §3). Names are case-sensitive. Names starting with
`_` are private to their module or class by convention (section 13.3).

```
var скорость = 200
create.Square("Кот", 0, 0, 100, 100)      # "Кот" becomes a known object name (§4.6)
Кот.x = 100
func прыжок(сила)
    Кот.jump(сила)
end
class Їжак
    var швидкість = 3
end
var уровень2 = 1                          # ASCII digits continue a name
```

Keywords and engine names stay English (`if`, `create`, `x`, `visible`).

- **Which characters.** `is_ident_start(c)` is `c == '_' || c.is_alphabetic()`,
  `is_ident_continue(c)` adds the ASCII digits. `char::is_alphabetic` is the Unicode `Alphabetic`
  property (letters of every script); for Latin, Cyrillic, Greek and CJK it equals UAX #31
  `XID_Start` in practice. Digits of other scripts and `²` do not continue a name; a name never
  starts with a digit. The modifier letter `ʼ` (U+02BC) is a letter and works. The two functions
  and `is_identifier(name)` are public (`murka_lang::lexer`) and used by `murka-core` (class
  hints, the scene code reader) so every place agrees.
- **No normalization.** The same letter can be one code point (`й` U+0439) or two (`и` +
  U+0306). Instead of NFC (which needs tables, i.e. a dependency) a **combining mark inside a
  name is an error**: `this name has a separate accent mark (U+0306); type the letter again as one
  letter (й, ё, ї)`. Keyboards type the one-code-point form, so the error is rare, and two names
  that look alike never appear silently. Strings (object names in quotes) are compared exactly.
- **Other characters** in a name: `'😺' cannot be part of a name: names use letters, digits and
  _`. An ASCII apostrophe right after a letter (`м'ята = 1`, Ukrainian words) starts a string, so
  the error says `an apostrophe ' starts a text, so it cannot be inside a name; write the name
  without it or with _`.
- **Look-alike letters** (`lookalike.rs`, a fixed table of about 40 Cyrillic and Greek letters
  that look like Latin ones: `а е о р с у х і`, `А В Е К М Н О Р С Т Х`, ...). A word that looks
  like a keyword but has such a letter is a lexer error: `'thеn' looks like the keyword 'then',
  but its letter 'е' is Cyrillic; type the word with Latin letters`. A name or member that is
  **not found** is compared with the candidates by "skeleton" first: `undefined name 'count': it
  looks like 'сount', but the letter 'c' is Latin in one of them` (compile time), or the note
  `'х' and 'x' look the same, but the letter 'х' in 'х' is Cyrillic` under a run-time error such
  as `GameObject has no property 'х'` or `there is no object named ...`. Names that are found
  get no warning, and mixed scripts in one name (`позицияX`) are fine.
- Edit-distance suggestions treat a case-only difference with Unicode case rules (`кот` vs
  `Кот` is one edit).
- The lexer decodes UTF-8 and works on `char`s; columns in diagnostics count characters.
  Symbols (interned names) are UTF-8 strings everywhere (VM, class registry, `.mscn` property
  and field names, JSON to the editor).
- **Data files stay readable by 1.0 players.** Writers of `.mscn`, `.mcol`, save data and the
  manifest write a key bare only when it is an ASCII name (`is_ascii_plain_name`) and quote it
  otherwise (`"Кот" = ...`); readers accept bare Unicode keys.
- Rejected: the `unicode-ident` crate and NFC normalization (new dependencies with no visible gain
  for Cyrillic; `docs/m16.md` §3.2–3.3). They could replace the two functions later without
  changing anything else.

### 2.3 Keywords

```
and       as        break     catch     class     const     continue  do
elif      else      end       extends   false     finally   for       from
func      global    if        import    in        is        nil       not
or        return    self      super     then      throw     true      try
var       while
```

`function` is a full synonym of `func` (M15.1): it works everywhere `func` does, including the
type name (`var f: function`), and it is reserved as well ("'function' is a keyword (the same as
'func')" when used as a name). Messages, `type(f)` and the docs write `func`.

Reserved for future use (they are errors as identifiers now): `await`, `enum`, `export`,
`match`, `signal`, `yield`. (`static` is an ordinary name: it is a physics body type.)

**Contextual words (M16).** These words are **not reserved**: they have a special meaning only in
one place and are ordinary names everywhere else (old games keep working, e.g. `var every =
1.2`):

| Word | Special only here | Section |
|------|-------------------|---------|
| `every` | at the start of a statement, when `do` follows later on the same line outside brackets: a timer block | §7.7 |
| `ms`, `s`, `m`, `h` | right after the time of `every`, and after the value of a `wait` written without parentheses (`wait 500 ms`) | §6.2, §7.7 |
| event names of the host (`pressed`, `hold`, `released`, `collision`, `back`) | at the start of a statement, followed by `(` with texts in quotes (or `.class(`): an event handler without `func`; not when the file declares that name itself | §8.1 |
| `auto`, `box`, `circle`, `texture`, `collision` | as the whole value after `body.shape =` and on either side of `==` / `!=` with `body.shape` (`HostInfo::property_words`); elsewhere `x = box` is an undefined name with a note | engine-api.md §10.2 |

Any keyword may be a **member name after `.`**: `create.class.Player(...)`, `find.class("Enemy")`,
`func collision.class("A")` (engine-api.md §6). Scripts cannot declare such members (a field or
method name must be an identifier); they come from engine modules and objects.

### 2.4 Literals

| Kind | Examples | Notes |
|------|----------|-------|
| nil | `nil` | |
| bool | `true`, `false` | |
| int | `42`, `1_000_000`, `0xFF`, `0b1010` | 64-bit signed. Out-of-range literal is a compile error. `_` separators allowed between digits. |
| float | `3.14`, `0.5`, `1e-3`, `2.0e10`, `1_000.5` | 64-bit IEEE. Needs a digit before `.` (`.5` is invalid). |
| string | `"hi"`, `'hi'`, `"""multi-line"""` | See section 11. |
| f-string | `f"hp = {self.hp}"` | Interpolation, section 11.3. |
| list | `[1, 2, 3]`, `[]` | Trailing comma allowed. |
| map | `{name: "cat", "two words": 2, [k]: v}`, `{}` | Section 10.2. |

### 2.5 Operators and punctuation

```
+  -  *  /  //  %  **  &  |  ^  ~  <<  >>
== !=  <  <=  >  >=
=  +=  -=  *=  /=  //=  %=  **=
(  )  [  ]  {  }  ,  .  :  ->
```

`->` is reserved for return type annotations (not used in v0.1).

### 2.6 Newlines and statement termination

- A newline ends a statement. `;` may also separate statements on one line.
- A newline is **ignored** inside `( )`, `[ ]` and `{ }`, and after a token that cannot end an
  expression (a binary operator, `,`, `=`, a compound assignment operator, `.`). This allows
  natural line breaks:

  ```
  total = price * count +
          shipping
  enemies = [
      spawn(1),
      spawn(2),
  ]
  ```
- Indentation is not significant. Blocks are closed with `end`. The formatter uses 4 spaces.
- `then` (after `if`/`elif` conditions) and `do` (after `while`/`for` headers) are required. They
  allow one-line forms: `if dead then return end`.
- Event handlers, also without `func`, and `every` blocks have one-line forms too (M16):
  `pressed("Jump") Player.jump(500) end`, `every 1 s do timer += 1 end`. A call without
  parentheses works as a statement of a one-line block: `if hit then jump 500 end` (§6.2).

## 3. Values and types

| Type name | Values | Notes |
|-----------|--------|-------|
| `nil` | `nil` | Absence of a value. |
| `bool` | `true`, `false` | |
| `int` | 64-bit signed integers | Overflow is a **runtime error** (no silent wrap). |
| `float` | 64-bit IEEE floats | |
| `string` | Immutable UTF-8 text | |
| `list` | Ordered, growable sequence | Reference type. |
| `map` | Key/value table, **insertion-ordered** | Reference type. |
| `range` | Result of `range(...)` | Immutable, iterable. |
| `func` | Functions, closures, bound methods, native functions | |
| *class name* | Instances of a user class or an engine class | Reference type. |
| `module` | Imported module object | |

`type(v)` returns the type name as a string (for instances: the class name; for a class
itself: `"class"`; bound methods are `"func"`).

### 3.1 Truthiness

Only `nil` and `false` are false. Everything else is true, **including `0`, `""` and `[]`**
(as in Lua). This avoids a whole class of bugs where a valid value of `0` is treated as "missing".

### 3.2 Equality

- `==` / `!=` compare `nil`, `bool`, numbers and strings **by value**. `1 == 1.0` is `true`.
- Lists, maps, instances, functions and engine objects compare **by identity**. (`[1] == [1]` is
  `false`.) The same engine object (for example the same node) is always the same VM object, so
  identity comparison works for nodes.
- Comparing values of different types with `==` is `false`, never an error.
- `<`, `<=`, `>`, `>=` work on two numbers or two strings (lexicographic by code point). Anything
  else is a runtime error.
- Comparisons do not chain: `a < b < c` is a compile error.

### 3.3 Numbers

- `int op int` gives an `int`, except `/` which always gives a `float`.
- If either operand is a `float`, the result is a `float` (int is converted).
- `//` is floor division and `%` is floored modulo (sign of the divisor, like Python): useful for
  wrapping angles and grid indices.
- Integer division or modulo by zero is a runtime error. Float division by zero follows IEEE
  (`inf`, `nan`).
- `**` with two ints and a non-negative exponent gives an int (overflow is an error). Otherwise it
  gives a float.
- Conversions: `int(x)` (truncates floats toward zero, parses strings), `float(x)`, `str(x)`.
  There are no implicit conversions other than int to float in arithmetic and in typed stores
  (section 5).
- `str(1.0)` is `"1.0"`. Floats always print with a decimal point or exponent, using the shortest
  representation that round-trips.

## 4. Variables and scope

MurkaPL variables are **local by default**. There are four levels of scope: function (including
nested blocks), module, **global** (shared by all modules, section 4.5), and the built-in prelude.

### 4.1 Declaration by assignment

A plain assignment `name = value` resolves `name` in this order:

1. A local or parameter of the current function that is already declared (textually earlier).
2. A local of an enclosing function (a closure variable / upvalue).
3. Inside a method: a member of the class (section 9.4), which is `self.name`.
4. A module-level variable of the current module (declared anywhere at the top level of the file).
5. A global variable (section 4.5).
6. Otherwise it **declares a new local** of the current function.

Reading a name uses the same order, then the built-in prelude, then the names the game engine
knows (objects and sounds, section 4.6). This is the order of `engine-api.md` §2.3.

```
score = 0                 # module-level variable

func addPoints(n)
    score += n            # rule 4: updates the module variable
    bonus = n * 2         # rule 6: new local of addPoints
end

func makeCounter()
    count = 0             # new local of makeCounter
    return func()
        count += 1        # rule 2: updates the captured variable
        return count
    end
end
```

Locals declared by assignment have **function scope**: they are visible from the point of
declaration to the end of the function, also after the block they were declared in:

```
func pick(flag)
    if flag then
        result = "yes"
    else
        result = "no"
    end
    return result         # fine: result is a function-scope local
end
```

All locals start as `nil` when the function is entered, so reading a local whose assignment was
skipped at runtime gives `nil`, not an error.

Exceptions with **block scope**: `for` loop variables (fresh for every iteration, visible only in
the loop body) and the `catch` variable (visible only in the catch block).

### 4.2 Explicit declaration with `var`

`var name = value` always declares a **new** variable in the current scope (function scope inside
functions, module scope at the top level), even if an outer variable with the same name exists. Use
it to make sure that a helper variable does not update a module variable by accident.

```
i = 10                    # module variable
func f()
    var i = 0             # new local; the module's i is not changed
end
```

Declaring the same name twice with `var` in one function (or twice at the top level of one module)
is a compile error. Reading a name that is not declared anywhere is a compile error
("undefined name 'x'"), with a "did you mean" hint.

### 4.3 Constants

`const NAME = value` declares a binding that cannot be reassigned (compile error). The value itself
is not frozen: a `const` list can still be modified. Top-level `func`, `class` and `import` bindings
are also constant.

### 4.4 Module level

Top-level statements run once, when the module is first imported. Module-level declarations are
collected **before** compiling function bodies, so a function may use a module-level function,
class or variable that is declared further down in the file.

### 4.5 Global variables

```
global score = 0
global const MAX_LEVEL = 10
global lives: int = 3
global names: list               # no value: the lock default (nil here)

func addPoints(n)
    score += n                   # the global (no local or module variable is named score)
    global.lives -= 1            # always the global
end
```

- `global [const] name [: type] [= value]` is allowed only at the top level of a file (not in a
  block or function). A global is visible in **every module** of the program without `import`.
  Type locks and `const` work as for other variables (section 5); the lock default is used when
  there is no value.
- A global has no value until a declaration or a store gives it one; reading it before is a
  runtime error (`global 'score' has no value yet (its 'global' declaration has not run)`). The
  value after `=` is evaluated **only while the global has no value**: a module that runs again
  (a scene script started again) keeps the global's value.
- Name order: locals, upvalues and module-level names (also a `var` with the same name in another
  file) hide a global; a global cannot have the name of a built-in or of a host prelude name (a compile error). A plain assignment `score = 1`
  to a name that is a global (and not a local or module variable) assigns the global, also at the
  top level (it makes no module variable). `global.name` always means the global; it is a compile
  error if no module declares `name`.
- Which globals exist is known at compile time from the `global` declarations of every file of
  the project (the project index, section 13.6), also of files that are not imported; files
  compiled earlier in the same VM count too. A global declared only in a file that has not run
  yet has no value (reading it is the runtime error above; assigning it works).
- One module may declare a global once; a module variable or a built-in name with the same name
  is a compile error. Several modules may declare the same global if the declarations agree
  (same `const`, same lock type as written); otherwise each disagreeing declaration is a compile
  error that names the other one.
- `const` and locks are also checked at run time, in every module.
- The host keeps the globals for the whole game run (they survive scene switches); it can list
  them (`save.all()`), set them (loading saves) and remove all values (`game.restart()`), see
  section 24.8.

### 4.6 Names the engine knows (objects and sounds)

In a game, a bare name may be the name of an object or a sound (`engine-api.md` §2):

```
create.class.Player("Player", 300, 300)
load.audio("Music", "music.mp3")
Player.jump(500)               # the object named "Player", looked up when the line runs
Music.stop                     # the sound named "Music" (audio.Music)
```

- **Known names** are the names given in quotes to the host's *name-defining calls* anywhere in
  the project (`create.Square("InLeft", ...)`, `create.class.Player("Player", ...)`,
  `load.audio("Jump", ...)`, ... — the host lists the calls) and the names the host supplies
  itself (object names of `.mscn` scenes). A name made at run time (`f"Enemy{i}"`) is not
  known; a typo stays a compile error (`undefined name 'Plyaer' (did you mean 'Player'?)`).
- A known name is used only when nothing else of section 4.1 has that name (locals, members,
  module names, globals and built-ins come first). An object name compiles to a lookup through
  the host when the line runs (instruction `GetHostName`); if no object has the name then, the
  host raises the error (`there is no object named 'Player' in this scene`).
- **Class and object with one name**: when a module-level class (declared in the file or
  imported with `from ... import`) has the name of a known object, the bare name means the
  object, except where only a class makes sense: after `extends`, after `is`, as a lock type
  (`var p: Player`), and as the callee of a direct call (`Player()`). `create.class.Player` is a
  member access and is not affected. A bare class-and-object name as a statement is checked when
  it runs.
- **Sound and object with one name**: a bare name means the sound only when no object of that
  name is known; when both are known it means the object, and the compiler warns at each use:
  `'Jump' is both an object and a sound; this means the object — write audio.Jump for the
  sound`. A bare sound name compiles to a member of the host's sound module (`audio.Music`).
- Without a game engine (`murka script`) no names are known and nothing changes.

## 5. Type-locked declarations

```
var speed: float = 200
var name: string = "Murka"
var target: Enemy = nil
var hp: int               # default value: 0
```

`var name: type = value` declares a variable whose type is **locked**. Storing a value of another
type in it is an error. This works for locals, module variables, class fields and function
parameters (`func hit(amount: int)`).

### 5.1 Lockable types

| Type | Accepts | Default if no initializer |
|------|---------|---------------------------|
| `int` | int | `0` |
| `float` | float, and int (**converted to float** on store) | `0.0` |
| `bool` | bool | `false` |
| `string` | string | `""` |
| `list` | list or `nil` | `nil` |
| `map` | map or `nil` | `nil` |
| `func` | any callable or `nil` | `nil` |
| `any` | anything (documents intent; useful for parameters) | `nil` |
| *ClassName* | instance of that class or a subclass, or `nil` | `nil` |

Primitive types (`int`, `float`, `bool`, `string`) never accept `nil`. Reference types accept
`nil`. `func` accepts exactly what `x is func` is true for (functions, closures, bound methods;
not classes). `nil` is not a lock type. A module variable reads as `nil` until its declaration
runs, even if it is locked. Class names may be qualified: `var e: enemy.Enemy`. Engine classes (for example node types)
can be used as lock types the same way as user classes.

Resolved in M4: a qualified lock type has exactly the form `module.Class`, where `module` is a
top-level `import` (or a `from` import that gives a module); the class is looked up when the
lock is checked, so it may come from a module that is still loading. A name bound with
`from "x" import Name` may be used as a lock type (checked at run time); a module binding may
not (`'enemy' is a module, not a class`).

Typed lists and maps (`list[int]`) and return type annotations (`-> int`) are reserved for later.

### 5.2 When the check happens

- **Compile time**, where it is obvious from the source: storing a literal of the wrong type, or a
  value whose type the compiler knows (another locked variable, a literal-only expression). This is
  a compile error.
- **Runtime**, on every store into a locked variable, field or parameter whose value type is not
  known at compile time. A failed check is a runtime error naming the variable, the expected type
  and the actual type: `cannot assign string to 'speed' (locked to float)`.

The compiler never rejects a program just because it cannot prove a type: dynamic code always works,
and the check moves to runtime.

Resolved in M3: the compiler knows the type of literals, f-strings, list/map/function literals,
the results of `not`, comparisons, `is` and `in`, and locked locals and parameters (not module
variables). A parallel assignment with a locked target stores left to right, so the first
failing target is the one reported.

### 5.3 Why locked types matter to the engine

Locked class fields have a known type, so the editor shows them in the inspector and `.mscn` files
can store their values (see `docs/mscn.md`). Visual scripting will use the same type information
for typed pins.

## 6. Expressions

### 6.1 Operator precedence

From lowest to highest. All binary operators are left-associative except `**`.

| Level | Operators | Notes |
|-------|-----------|-------|
| 1 | `or` | Short-circuit; returns the deciding operand (`a or b`). |
| 2 | `and` | Short-circuit; returns the deciding operand. |
| 3 | `not` | Unary, returns bool. |
| 4 | `==` `!=` `<` `<=` `>` `>=` `is` `is not` `in` `not in` | Non-chaining. |
| 5 | `\|` | Bitwise or (ints). |
| 6 | `^` | Bitwise xor. |
| 7 | `&` | Bitwise and. |
| 8 | `<<` `>>` | Shifts (arithmetic right shift). |
| 9 | `+` `-` | `+` also concatenates two strings or two lists. |
| 10 | `*` `/` `//` `%` | `string * int` repeats the string. |
| 11 | unary `-` `~` | |
| 12 | `**` | Right-associative; `-2 ** 2 == -4`. |
| 13 | call `f(x)`, index `a[i]`, field `a.b` | Postfix. |

- `x is T` checks the type: `T` is a class (user or engine) or a built-in type name
  (`x is int`, `x is list`). It is true for subclasses. The built-in names are `nil`, `bool`,
  `int`, `float`, `string`, `list`, `map`, `func`, `range` and `any` (always true); they always
  mean the type, even if a variable of that name exists. Anything else is evaluated as an
  expression that must give a class (otherwise a runtime error).
- `x in c` checks membership: an element of a list, a key of a map, a substring of a string, a value
  in a range.
- There is no implicit string conversion: `"hp: " + 5` is an error. Use `str(5)` or an f-string.
  The error (also `5 + " lives"`, a float or a bool with a string) shows that usage and an
  example under it (§22.1).
- There is no conditional (ternary) expression in v0.1. `cond and a or b` works when `a` is truthy.

### 6.2 Calls

`f(a, b)`. Arguments are positional. Missing trailing arguments take their default value (if the
parameter has one) or are an error. Extra arguments are an error. Named arguments are reserved for
later.

**Statement-level calls without `()`** (engine-api.md §20 L12): a statement that is only a member
access or only a name is a call with no arguments:

```
Music.pause                  # Music.pause()
self.reset                   # self.reset()
super.ready                  # super.ready()
restart                      # restart(), when restart is a function
jump                         # self.jump() inside a method of a class with a jump method
f = Music.pause              # elsewhere: the method as a value, not a call
```

- Anywhere else (an assignment's value, an argument, an operand) the expression is a value as
  before.
- If the value cannot be called (anything but a function, a bound method or a callable engine
  object), the statement is an error: `this line does nothing: 'Player.hp' is a value, not an
  action`. It is a compile error when the compiler knows the value is not callable, otherwise a
  runtime error. Compile errors: a class name, declared or imported (`from "o" import P`, then `P`:
  `... is a class, not an action (write create.class.P(...) to make an object)`); an imported
  module (`import "o"`, then `o`) and an engine module (`create`); a locked local, parameter or
  module-level variable (`var x: int = 5`, then `x`); a locked field `self.f` or bare `f` in a
  method, also when the class extends an engine class; an engine property such as `camera.zoom`
  or a bare `isGrounded` in a method. Not known at compile time (runtime error): dynamic
  (unlocked) variables and fields, and fields inherited from a class of another file.
- `(f)` alone as a statement is a call too: a parenthesized expression alone is a call with no arguments, like `f`.
- The parser emits an ordinary call with no arguments, marked *implicit*
  (`CallStyle::Implicit`; the AST, visual scripts and the VM are otherwise unchanged).

**Calls without parentheses with values** ("command calls", M16, answers 110b, 116a, 117a,
`docs/m16.md` §1). A call that is a **whole statement** (at the start of a line, after `;`, or as
the statement of a one-line block) may leave out the parentheses also when it has values:

```
wait 2                       # wait(2)
wait 500 ms                  # wait(0.5): units only here (ms, s, m, h)
jump 500                     # jump(500): inside a class, self.jump(500)
Player.jump 500              # Player.jump(500)
print "hello"                # print("hello")
move 5, 0                    # move(5, 0): several values, separated by commas
create.Square "Кот", 0, 0, 100, 100
jump -5                      # jump(-5): a space before "-" and none after it
if hit then jump 500 end     # a one-line block
```

- The callee is one of the forms that may already be called without `()`: a name, a member access
  with any base, `super.name`, `global.name` (not a call, not an index). If the **next token on
  the same line** can start a value, the statement is a command call:

  | Next token | Meaning |
  |------------|---------|
  | number, string, f-string, name, `true`, `false`, `nil`, `self`, `super`, `global`, `not`, `func` (a function literal), `{` (a map) | the first value |
  | `-` or `~` with a space before it and none after it (`jump -5`) | a negative first value: `jump(-5)` |
  | `-` with spaces on both sides or none (`jump - 5`, `jump-5`) | a subtraction, as before (the line does nothing: error) |
  | `(` | a normal call: `jump (5)` = `jump(5)` |
  | `[` | an index, as before (`Enemy[2]`); a list value needs parentheses: `show([1, 2])` |
  | `=`, `+=`, ..., `,` | an assignment, as before: `x = 5`, `a, b = 1, 2` |
  | `.` | a member access (`Player.jump`) |
  | a binary operator (`*`, `==`, `and`, ...) | an expression, as before (error: the line does nothing) |
  | newline, `;`, `end`, `else`, `elif`, `then`, `do`, `catch`, `finally`, end of file | no value: the implicit call above (`Music.pause`) |

  The values are ordinary expressions (`jump height * 2`, `print f"hp = {hp}"`); further values
  follow after `,`. There is no clash with parallel assignment: in `a, b = 1, 2` the comma comes
  right after the first expression, in `move 5, 0` after a value.
- **Units in `wait`** (117a): only in the command form of the bare name `wait`, a unit word after
  the value multiplies it: `wait 500 ms` = `wait(500 * 0.001)`, also `wait 2 s`, `wait 1 m`,
  `wait 1 h`. `wait 2` and `wait(2)` are seconds. A unit anywhere else (`wait(500 ms)`,
  `Player.jump 5 s`) is an error: `time units work in every and after wait without parentheses:
  wait 500 ms`. Another word right after the value of a bare `wait` (`wait 1 sec`, `wait 1 H`) is
  `unknown time unit 'sec': use ms, s, m or h (no unit means seconds)`, with the usage of `wait`
  and the examples `wait 500 ms`, `wait 2 s`.
- Inside an expression nothing changes: `x = speed -1` is still `speed - 1`; `x = wait 2` and
  `if jump 5 then` are errors: `missing parentheses: inside an expression write wait(2)` (with the
  callee's usage and example; the docs note that `wait 2` works on a line of its own).
- **`wait 2 then ... end`** (a block after a call) is an error: `wait 2 then: a call does not
  start a block; write the lines that come after it below it`, with the example `wait 2` /
  `print("2 seconds passed")`. The same for `do`.
- **A value is not an action**: `Player.x 5`, `score -1`. The compiler reports it when it knows
  the value is not callable (the cases listed above for the implicit call); otherwise it is a
  run-time error. The message names the fix: `'Кот.x' is a value, not an action: to change it
  write Кот.x = 5`; for a negative value a note adds `to subtract write Кот.x -= 5`. (The
  command's site is kept as metadata for the error; no new instruction.)
- The parser emits an ordinary `ExprKind::Call` with `style: CallStyle::Command` (used only for
  messages and the formatter). The resolver, compiler, bytecode and VM are unchanged; a visual
  script builds a normal call.

## 7. Statements

### 7.1 Assignment

```
x = 1
self.hp -= 10
items[0] = "sword"
a, b = b, a              # parallel assignment: all right-hand values are evaluated first
size = 100, 500          # one target, several values: the list [100, 500]
```

In a parallel assignment the stores happen left to right after all right-hand values are
evaluated, so with a repeated target the rightmost value wins (`a, a = 1, 2` leaves `a == 2`).
Several targets need exactly one value each.

**One target with several values stores them as one new list** (engine-api.md §4.1):
`obj.size = 100, 500` is `obj.size = [100, 500]`, also for declarations (`var spawn = 0, 200`,
`const ORIGIN = 0, 0`, `global start = 0, 0`, class field defaults `size = 1, 1`). The values are
evaluated left to right. A locked target must accept a list (`list` or `any`), otherwise it is
the usual lock error (`cannot assign list to 'n' (locked to int)`). A compound assignment takes
exactly one value (`a += 1, 2` is a compile error; write `a += [1, 2]`).

Assignment targets: a name, a field (`obj.name`), an index (`obj[key]`), `global.name`. Compound
operators `+= -= *= /= //= %= **=` evaluate the target once. Assignment is a statement, not an
expression.

### 7.1.1 Smooth changes

```
InLeft.scale.smooth = 0.2, 1         # to 0.2 in 1 second
Player.size.smooth = 200, 100, 0.5   # several target values: the last value is the time
self.hp.smooth = 0, 1
camera.smooth = 0.2                  # not a smooth change: a normal property of camera
```

An assignment whose single target is `object.property.smooth` (the part before `.smooth` is itself
a member access) is a **smooth change** (engine-api.md §8): the AST node `Tween { object,
property, values }`. It evaluates the object, the values (at least two: the targets and, last,
the time in seconds) and calls the host's tween hook with `(object, "property", [targets],
seconds)`; the VM knows nothing else about tweens. Without a host hook (`murka script`) it is a
runtime error (`'scale.smooth' cannot run here: smooth changes need the game engine`).

- `.smooth` right after a name, `self` or `global.name` is a normal member named `smooth`,
  except inside a method when the name is a member of the class (section 9.4): there
  `alpha.smooth = 0, 1` is the smooth change of `self.alpha`.
- `a[0].smooth = ...` or `f().smooth = ...` is a compile error (`smooth works on object
  properties only`); so is a smooth change with one value, with several targets, or with a
  compound operator.

### 7.2 if / elif / else

```
if hp <= 0 then
    die()
elif hp < 20 then
    warn()
else
    heal()
end
```

### 7.3 while

```
while lives > 0 do
    playRound()
end
```

### 7.4 for ... in

```
for item in inventory do ... end          # list: values
for i, item in inventory do ... end       # list: index, value
for key in scores do ... end              # map: keys (insertion order)
for key, value in scores do ... end       # map: key, value
for i in range(10) do ... end             # 0..9
for i in range(2, 10, 2) do ... end       # 2, 4, 6, 8
for ch in "кот" do ... end                # string: characters
```

`range(stop)`, `range(start, stop)`, `range(start, stop, step)`: the end is exclusive. Iterating a
map while adding or removing keys is a runtime error. Iterating a list while changing its length is
allowed: the loop reads the current length on every step.

User classes can be iterable later through an iterator protocol (reserved, not in v0.1).

### 7.5 break, continue, return

`break` and `continue` apply to the innermost loop. `return` with no value returns `nil`. The return
value must start on the same line as `return`.

### 7.6 Empty blocks

A block may be empty: `func ready() end` is valid. There is no `pass`.

### 7.7 `every`: repeating timers (M16)

```
every 1 s do
    timer += 1
end
every 30 ms do create.Square("Enemy", 0, 0, 100, 100) end
every 5 m do ... end
every 2 do ... end              # no unit: seconds
every spawnTime s do ... end    # any expression for the time
every 1 s do
    if gameOver then break end  # break stops this timer
    spawn()
end
```

`every TIME [UNIT] do ... end` runs its body again and again, once every `TIME` of game time
(answers 114a, 118b, 119a; `docs/m16.md` §5). Units: `ms`, `s`, `m`, `h`; no unit means seconds.

- `every` is a **contextual word** (§2.3): it starts a timer only at the start of a statement
  with `do` later on the same line; `var every = 1.2`, `wait(every)` keep working. Units are
  words right after the time; `every delay * 2 m do` is `(delay * 2)` minutes. A glued unit
  (`every 1s do`) is a bad number with the note `write a space between the number and the unit:
  1 s`; an unknown word (`every 1 sec do`) is `unknown time unit 'sec': use ms, s, m or h (no unit
  means seconds)`; a missing `do` is `every needs a time and do: every 1 s do ... end`.
- **Time:** any expression, evaluated **once** when the `every` line runs; it must be a finite
  number greater than 0 (a literal `0` or less is a compile error, otherwise a run-time error:
  `every needs a time greater than 0, got -1`, `every needs a number for its time, got string`,
  `every needs a finite time`). To change the speed over time use `while ... do wait(t) ...
  end`.
- **First run after one interval**, not at once. Game time: it follows `game.timeScale` and stops
  while `game.paused`.
- **Long frames:** the timer keeps its own due time (no drift) and runs once for each due time
  that passed, **at most 10 runs per frame** (then the next one is due one interval later), so
  `every 30 ms` at 60 fps runs about 33 times a second and `every 1 ms` cannot freeze the game.
- **Each run is its own fiber**, so `wait` works inside. While the previous run still waits, a
  due run is **skipped** (runs never overlap).
- **Stopping:** `break` (not inside a nested loop) stops the timer; `continue` ends this run.
  `return` inside is a compile error (`return cannot be used inside every: write break to stop the
  timer, or continue to skip to its next run`). A timer also stops when its owner goes: the
  **scene** (top level of a scene script or of an imported file, `ready()` of the scene) ends,
  or its **object** (class body, the object's `ready()`) is destroyed; its waiting run is
  cancelled.
- **Where (118b):** at the top level of a file (also inside `if`, `elif`, `else`, `try`, `catch`,
  `finally` blocks there), in `ready()` (scene or class), and in a class body (§9.5). Anywhere else
  it is a compile error: inside a loop, a function, a method, an event handler or another
  `every`: `every can be written only at the top level of a file, in a class body or in ready()`;
  in `update(dt)`, `physicsUpdate(dt)`, `draw()`, `input(event)`: `every cannot be used in
  update(dt): it would start a new timer every frame; put it at the top level of the file or in
  ready()`. (So each `every` line runs once per scene start or per object.)
- **Errors in a run** are reported like errors in a handler; the timer keeps running. The script
  timeout counts per resume.
- **Order in a frame:** events due at the same game time run timers first: a `wait` that ends at
  the same time as a timer's due time continues after that run, so `every 250 ms` has run 8
  times when a `wait 2 s` started with it ends.
- **At most 10 000 timers at once.** A class-body `every` starts a timer for each object of the
  class; when its runs create objects of the same class, the timers multiply every frame. The
  `every` line that would start timer 10 001 is a run-time error: `too many every timers are
  running at once (the limit is 10000): an every in a class body starts a timer for every object
  of the class, so creating objects of the same class inside it makes more and more timers`, with
  the note `put this every at the top level of the scene script (one timer for the scene), or
  create objects of another class inside it` and an example. Normal games stay far below it.
- `murka script` has no timers: `every cannot run here: timers need the game engine (run the game
  with murka run)`.
- **Compilation (no new instructions):** the body is a closure without parameters (it captures
  locals as upvalues; in a class body it is a method closure with `self`); `break` compiles to
  `return true`, `continue` and the end of the body to `return nil`. The statement calls the
  hidden prelude native `<every>` with `(owner, time, unit factor, closure)`: `owner` is `self`
  in a class body and `nil` elsewhere (the running fiber's owner). The native checks the time and
  hands the timer to the host's **timer hook** (`Vm::set_timer_hook`, §21.4); a visual script
  builds the same `Every` node.

## 8. Functions

```
func add(a, b = 1)
    return a + b
end

double = func(x) return x * 2 end        # anonymous function (expression)

func apply(f, v)
    return f(v)
end
```

- Functions are first-class values.
- Parameters may have defaults (evaluated on each call, when the argument is missing) and lock
  types (`func move(dx: float, dy: float)`).
- Nested functions are closures: they capture variables of enclosing functions **by reference**
  (section 4.1, rule 2). Because locals have function scope, closures created in a loop share
  variables declared by assignment in that loop's function. `for` loop variables are fresh per
  iteration, so this works as expected:

  ```
  callbacks = []
  for i in range(3) do
      callbacks.push(func() return i end)   # returns 0, 1, 2
  end
  ```
- Recursion works. The call depth limit (default 1000) gives a catchable "stack overflow" error.
- Variadic parameters and named arguments are reserved for later.

### 8.1 Event handlers

```
func pressed("PlayButton")               # the object "PlayButton" was tapped
    scene.switch("Level1")
end
func collision.class("Player", "Enemy")  # filters are class names
    print(event.other)
end
class Button
    func hold("Jump") ... end            # a handler of the class
    func pressed() ... end               # a callback method (no texts in quotes)
end
```

- `func name("A", ...)` (texts in quotes right after `(`) or `func name.class(...)` declares an
  **event handler** (engine-api.md §7). It is allowed at the top level of a file and in a class
  body. A handler is not a name binding: it cannot be called by name and does not clash with a
  function of the same name; several handlers for one event run in the order written.
- Inside a handler the hidden parameter **`event`** is the value the host passes.
- The event names, the number of texts each takes and whether `.class` is allowed come from the
  host (`HostInfo::handler_events`); anything else is a compile error (`unknown event 'presed'
  (did you mean 'pressed'?)`, `the event 'pressed' takes 1 name(s) in quotes, found 2`, `the event
  'pressed' has no '.class' form`). Without a host (`murka script`) there are no events.
- A handler compiles to a function `func(event)` (a method with `self` in a class) and an entry
  `(event, filter kind, filter texts, function)` in the module's or class's handler table; a
  class's table starts with its parent's entries. The host reads the tables and calls the
  handlers (section 24.8).
- In a class, a method without parameters whose name is a host event (`func pressed()`) is a
  normal method (an engine callback, section 21.3) with the hidden `event` as an optional
  parameter; `func collision(other)` is a normal method.

**Handlers without `func`** (M16, answer 113a, `docs/m16.md` §4). The same handlers may be
written without the word `func`; the meaning, the checks, the hidden `event` and the handler
tables are the same, and the `func` form keeps working:

```
pressed("Jump")
    Player.jump(500)
end
released("Skin1") Player.texture = load.texture("skin1.png") end
collision.class("Player", "Coin")
    destroy.object(event.other)
end
back()
    game.exit
end
class Button
    pressed()            # this object was tapped (= func pressed())
        alpha = 50
    end
end
```

- The parser gets the host's events through `ParseOptions { aliases, events, docs }`
  (`ParseOptions::of_host(&HostInfo)`, `parse_with_options`; `murka script` passes none, so it has
  no events). At the start of a statement `NAME` is an **event header** when `NAME` is a host
  event, the file does not declare `NAME` itself (`func NAME(...)` as a normal function, `var`,
  `global`, `const`, `class`, `from ... import NAME`, a top-level `NAME = ...`), it is followed by
  `(` with only texts in quotes (or `.class(` with texts), and after `)` comes the end of the
  line, `;` or the next statement on the same line. An empty `()` counts only for an event
  without names (`back()`) or in a class body (`pressed()`, `hold()`, `released()`, the callback
  methods). A `)` followed by `.`, `[`, `(`, `=` or an operator is an expression.
- The AST is the same `StmtKind::Handler(HandlerDecl)` / `ClassMember::Handler` (in a class
  body `pressed()` is the same `ClassMember::Method` as `func pressed()`); the new field
  `with_func: bool` only chooses the form shown in messages and hints.
- No engine function is named like an event, so without a declaration of your own such lines
  could not be calls. If the file has its own `pressed`, `pressed("A")` calls it, and the
  compiler warns (top level): `this file has its own 'pressed', so pressed("A") here calls it
  instead of starting an event handler; rename your 'pressed'`.
- A header inside a function or loop is still recognized (so its `end` does not close the outer
  block) and reported with the usual "handlers only at the top level or in a class" error.
- `pressed()` at the top level: `undefined name 'pressed'` with the note `an event handler needs a
  name in quotes: pressed("Jump") ... end`. `collision(other) ... end` in a class: `a handler
  without func takes names in quotes; for a parameter write func collision(other) ... end`.
- Calls without parentheses (§6.2) do not apply: a header has parentheses; `pressed "Jump"` is a
  command call of an undefined `pressed`.
- **A stray `end` after such a line** (the would-be handler's `end`, at the top level) explains
  the header. When the file has its own `pressed` and writes `pressed("A") ... end` with a body:
  `this file has its own 'pressed', so pressed("A") on line 5 calls it instead of starting an
  event handler, and this 'end' has nothing to close`, with the note `rename your own 'pressed'
  (or remove it); then pressed("A") ... end is an event handler` and an example. For other
  near-headers the error stays `unexpected 'end' (nothing to close here)` with a note naming the
  line and the right header: `pressed(A)` (`the object's name goes in quotes: pressed("A")`),
  `pressed "A"` and `back` (`the event name needs parentheses`), `Pressed("A")`, `Back()`
  (`event names are written in small letters`).

### 8.2 Callbacks named like built-ins

A top-level function whose name is both a scene callback of the host (`HostInfo::module_callbacks`:
`ready`, `update`, `draw`, `input`, ...) and a built-in name (the `draw` module, the prelude
`input()`) does **not** hide the built-in (`engine-api.md` §20 L16):

```
func draw()
    draw.rect(0, 0, 10, 10, RGB(255, 0, 0))   # the draw module
end
```

The function still has its module variable (the host finds it with `Vm::module_var`, other
modules with `module.draw`), but bare names in the file skip it; assigning to it is an error
(`cannot assign to 'draw': top-level functions are constant`). In classes this follows from
section 9.4 (built-in names are never members). Without a host (`murka script`) nothing changes:
`func input()` hides the prelude `input`.

## 9. Classes

```
import "enemy"

class Player extends Sprite            # Sprite: an engine class (illustrative)
    var speed: float = 200             # locked field
    hp = 100                           # dynamic field with a default
    nameTag = ""                       # every field must be declared in the class body
    const MAX_HP = 100                 # class constant

    func init(name)                    # constructor, optional
        self.nameTag = name
    end

    func hit(amount: int)
        self.hp -= amount
    end
end

class Boss extends enemy.Enemy
    func hit(amount)
        super.hit(amount // 2)
    end
end

p = Player("hero")                     # calling a class creates an instance
```

### 9.1 Members

- **Fields** are declared in the class body: `name = default` (dynamic) or
  `var name: type = default` (locked). Defaults are evaluated **per instance**, so `items = []`
  gives each instance its own list. `name = value` and `self.name = value` for a name that is
  already a member set that member instead (section 9.5).
- **Constants**: `const NAME = value`, read as `Player.MAX_HP` or `self.MAX_HP`.
- **Methods**: `func name(...) ... end`. Inside, `self` is the instance. Methods are called with
  `obj.method(args)`; `obj.method` without a call gives a bound method (a callable value).
- Assigning to a field that is not declared in the class (or its parents) is a runtime error
  (`Player has no field 'helth'`). The compiler warns when it can see the mistake. Use a map for
  free-form data. This catches typos and gives instances a fixed, fast layout.
- Resolved in M3: the warning is given for `self.name = ...` in a method when every parent of
  the class is declared in the same file (otherwise the full field set is only known at run
  time). `Player.NAME` reads constants only; classes are read-only (`Player.X = 1` and
  assigning to a method or constant through an instance are runtime errors). A field that
  holds a function is called with `obj.field(args)` without `self` (fields are looked up first).

### 9.2 Construction

`ClassName(args...)`:

1. Allocates the instance (for classes that extend an engine class, the engine first creates the
   native object, for example a new node that is not yet in the scene tree).
2. Initializes fields with their defaults, base class first.
3. Calls `init(args...)` if the class (or a parent) defines it. A child `init` does **not** call the
   parent `init` automatically; call `super.init(...)` explicitly when needed.

Resolved in M3: default expressions may use `self` (fields declared earlier, and all parent
fields, are already set). Fields without a default get the lock default (§5.1) or `nil`. The
value `init` returns is ignored; a class without `init` takes no arguments.

### 9.3 Inheritance and `super`

- Single inheritance: `class B extends A`. `A` is a user class (possibly from another module:
  `extends enemy.Enemy`) or an engine class.
- Methods override by name. `super.method(args)` calls the parent class's version.
- Declaring a field with the same name as a parent's field, or as a property of the engine base
  class, is a compile error (when the engine class is known at compile time) or a load-time error.
- `x is Player` is true for `Player` and all subclasses.
- `str(obj)` calls `obj.toString()` if defined, otherwise gives `<Player>`. (A method still named
  `to_string`, the name before M4.5, is a normal method; the compiler warns that it is not
  called automatically. The same warning is given for `physics_update`.)
- Resolved in M3: in one file, a parent class must be declared before its child. The compiler
  reports a duplicate member name in one class body and a field that a parent of the same file
  already declares; every other clash (for example a method named like a parent's field, or a
  field of a parent from elsewhere such as `Error`) is an error when the class is created.
  Methods and constants may override the parent's. `print`, `str()` and f-strings call
  `toString()` (it must return a string); instances inside lists and maps are shown as
  `<Player>`.
- Resolved in M4: `extends enemy.Enemy` reads the path like an expression when the class is
  created (an error if it is not a class, or, in an import cycle, if it is not defined yet);
  `super` works across modules. A member of a script class (field, method or constant) may not
  reuse the name of a property of its engine base class, and a field or constant may not reuse
  the name of an engine method: a compile error when the class directly extends an engine class
  from the prelude, otherwise an error when the class is created. Engine constants can be
  overridden (like script constants).
- Decided after M4: a script subclass **may override engine methods**. The override is what
  scripts, bound methods and the host (`call_method`, engine callbacks; `callback_mask` has the
  bit either way) call for objects of that class; other objects of the engine class keep the
  engine method. `super.m(...)` inside the override calls the engine version; `super.m()` for a
  method that neither a script parent nor the engine class has is an error (`Thing has no
  method 'm'`). Engine classes act as if they had an empty `init()` without parameters, so
  `super.init()` in a class whose parents up to the engine class define no `init` does nothing
  (`super.init(1)` is an arity error: `Thing.init() takes 0 arguments but 1 was given`).

- Decided in M4.5 (`engine-api.md` §3.1): in a game, a class without `extends` extends the
  host's **default base class** (`GameObject`; `HostInfo::default_base`), so every class is a
  game object with its properties, methods and events, `super` works, and its members may not
  reuse the base's property names (section 9.3 above). In `murka script` there is no default
  base: classes are plain.

Operator overloading for user classes is reserved for later. Engine-provided value types may define
operators natively (section 24.4).

### 9.4 Optional `self`

Inside a method (and in functions written inside a method), a bare name that is a **member** of
the class means `self.<name>` (`engine-api.md` §3.3):

```
class Cube
    var taps = 0
    func pressed()
        taps += 1                  # self.taps += 1
        alpha.smooth = 50, 0.3     # a smooth change of self.alpha
        if isGrounded then         # self.isGrounded
            jump(500)              # self.jump(500)
        end
        reset                      # self.reset() (a statement-level call, section 6.2)
    end
    func reset() taps = 0 end
end
```

- **Members** are the fields, methods and constants of the class and of all its parents (in any
  file of the project, section 13.6), and the properties, methods and constants of the engine
  base class (also the default base). Class-body lines that set members (section 9.5) count.
- **Locals and parameters come first**: in `func hit(x)`, `x` is the parameter and `self.x` the
  property. A new local named like a member needs `var` (`var x = 5`); **`x = 5` sets the member**
  (behavior change of M4.5: before, it made a local).
- **Members come before module-level names and globals**: a field `speed` hides a module
  variable `speed` inside the methods.
- **Built-in names are never hidden**: `type(v)`, `print(...)`, `draw.rect(...)` always mean the
  built-in, even if the object has a property with that name (`self.type` is the property).
  Assigning to a built-in name in a method is a compile error: `'type' is a built-in name, so it
  does not mean self.type here: write self.type = ... to set the property, or var type = ... for
  a new variable` (for a built-in that is not a member: `cannot assign to the built-in name
  'print' inside a method: write var print = ... for a new variable`). A module variable or a
  global named like a built-in hides it as before. **Exception: member words.** The host may
  list prelude names that a member of the same name hides (`HostInfo::member_words`). The engine
  lists `fixed`: it is the choice word of `Move.type = fixed` (a joystick, M15.1 §8) and also the
  property `fixed`, so inside a class (methods and class-body lines) a bare `fixed` reads and
  sets `self.fixed`, as before the constant existed; there the joystick's type is written
  `type = "fixed"`.
  Reading or calling a built-in name in a method of a class that declares a method or field of
  the same name compiles with a warning (`'wait' here is the built-in wait, not the method
  Q.wait: write self.wait to use the method`); engine-base properties such as `type` give no
  warning, and neither does a member access on the built-in when the class member is a method
  (`draw.rect(...)` inside `func draw()`: a method has no members, so only the built-in fits).
  A member access when the member is a field (`camera.x` in a class with `var camera`) still
  warns.
- Compile errors for stores: `cannot assign to 'jump': it is a method of Cube`, `cannot assign
  to constant 'K'`, `cannot assign to 'isGrounded': it is a read-only property of Cube`.
- A parent the compiler cannot find (for example a class value made at run time) adds no
  members; such names keep the rules of section 4.1 without members.

### 9.5 Class-body lines that set properties

```
class Player
    self.texture = load.texture("player.png")   # sets the property for every new object
    size = 64, 128                              # the same: size is a GameObject property
    type = dynamic                              # the property, although type is a built-in
    var taps = 0                                # a new field
    lives = 3                                   # not a member: a new field
end
```

| Line in the class body | Meaning |
|------------------------|---------|
| `var p ...` | always declares a field |
| `p = v` | sets the member `p` when it is inherited (a parent's field, an engine property); otherwise declares a field |
| `self.p = v` | sets the member `p` when it is inherited or a member of this class; otherwise declares a field |
| `const`, `func` | as before |
| an event handler with or without `func` (`pressed() ... end`, `hold("Jump") ... end`) | as before (§8.1) |
| `every TIME [UNIT] do ... end` (M16) | a timer **per object**: it starts when the object is created, with the class-body lines, before `init()`; owner = that object; `self` and members work inside (§7.7) |
| anything else (a call, `if`, `x += 1`, ...) | compile error: `only fields, constants, methods and property settings are allowed in a class body: put this code into func ready()` |

- The lines run for every new object **in body order together with the field defaults**, base
  class first, before `init()` (section 9.2). Their values may use `self` and members.
- Setting a method, a constant or a read-only property is a compile error (`cannot set 'jump' in
  the class body: it is a method of the class`).
- Behavior change: `hp = 2` in a class whose parent declares `hp` used to be a duplicate-field
  error; it now sets the parent's field. `var hp = 2` is still an error.

## 10. Lists and maps

### 10.1 Lists

```
xs = [10, 20, 30]
xs[0]          # 10 (indices start at 0)
xs[-1]         # 30 (negative indices count from the end)
xs.push(40)
len(xs)        # 4
```

Out-of-range index is a runtime error. Core list methods (part of the language library, not the
engine API): `push(v)`, `pop()`, `insert(i, v)`, `removeAt(i)`, `remove(v)`, `clear()`,
`contains(v)`, `indexOf(v)`, `slice(a, b)`, `sort()`, `sort(keyFunc)`, `reverse()`, `copy()`,
`join(sep)`. Exact names are finalized together with the standard library.

### 10.2 Maps

```
m = {name: "Murka", lives: 9}          # bare identifier key = string key
m = {"two words": 1, [10]: "ten"}      # string literal key; [expr] computed key
m["name"]                              # "Murka"
m.get("age", 0)                        # default if missing
```

- Keys: `nil` is not allowed; `nan` is not allowed. Strings, ints, floats, bools, and reference
  values (by identity) are allowed. A float key with an integral value is the same key as the int
  (`m[1]` and `m[1.0]` are one entry).
- `m[key]` for a missing key is a runtime error; use `m.get(key, default)` or `key in m`.
- Iteration order is **insertion order** (deterministic, which matters for saves and replays).
- Maps have no field syntax: `m.name` is an error ("map has no field 'name'; use m["name"]").
  This keeps field access (instances, engine objects) separate from data access.
- Core methods: `get`, `set`, `remove`, `contains`, `keys`, `values`, `clear`, `copy`.

## 11. Strings

### 11.1 Literals

`"..."` and `'...'` are the same. `"""..."""` spans lines (a newline right after the opening quotes
is dropped). Escapes: `\n \t \r \\ \" \' \0 \xHH \u{HHHHHH}`. An unknown escape is a compile error.

### 11.2 Semantics

- Strings are **immutable**.
- `len(s)` counts **characters** (Unicode code points), not bytes: `len("кот") == 3`. Indexing
  `s[i]` and `s.sub(a, b)` use character positions. (The VM caches an "ASCII only" flag so that
  common ASCII strings index in O(1).)
- `+` concatenates, `*` repeats, `in` finds substrings, `<` compares by code point.
- Core methods: `sub`, `find`, `split`, `replace`, `trim`, `upper`, `lower`, `startsWith`,
  `endsWith`, `format`-like helpers. Finalized with the standard library.
- Core names are **camelCase** (engine-api.md E5): `removeAt`, `indexOf`, `startsWith`,
  `endsWith`, `toString`, `physicsUpdate`. The names used before M4.5 (`remove_at`, `index_of`,
  `starts_with`, `ends_with`, `to_string`) do not exist; using one gives `list has no method
  'remove_at' (did you mean 'removeAt'?)`.

### 11.3 f-strings

```
label = f"HP: {self.hp}/{Player.MAX_HP}"
literalBraces = f"{{not interpolated}}"
```

Each `{expr}` is evaluated and converted with `str()`. Format specifiers (`{x:.2}`) are reserved.

The braces hold any expression, including strings with the f-string's own quote, maps and
nested f-strings (like Python 3.12): the lexer reads the expression as tokens up to the `}`
that matches the `{` (it counts the braces of maps and skips braces inside strings). The quote
may also be written escaped, as in a plain string; both lines mean the same:

```
print(f"Record: {load.data("best", 0)}")
print(f"Record: {load.data(\"best\", 0)}")
print(f"{ {"a": 1}["a"] }")          # a map: a space after the first '{' ('{{' is a brace)
```

An escaped string (`\"best\"`) ends at the next `\"`; other escapes (`\n`, `\t`, ...) work in
it. Errors: a `{` without its `}` on the line ("unterminated '{' in f-string"), and an escaped
string that does not end with an escaped quote ("unterminated string in f-string").

## 12. Errors

### 12.1 Raising and catching

```
try
    data = loadLevel(name)
catch err
    print(f"could not load {name}: {err.message}")
    data = defaultLevel()
finally
    loading = false
end

throw Error("level file is broken")
throw "short message"          # any value can be thrown
```

- `throw value` raises an error. If `value` is not an `Error` instance, it is wrapped:
  `Error(message = str(value), value = value)`. So `catch` always receives an `Error`.
- `Error` is a built-in class with fields `message`, `value`, `trace` (a list of strings like
  `"scripts/player.murka:12 in Player.update"`). User classes may extend `Error`; use
  `if err is MyError then ... else throw err end` to filter.
- `catch` without a name is allowed. `catch` may be omitted when `finally` is present.
- Resolved in M3: `Error(message = "", value = nil)` converts the message with `str()`;
  `str(err)` (and so `print(err)`) gives the message. Runtime errors of the VM have `value =
  nil`. `trace` is set where the error is first **thrown** (not where it is created), and a
  rethrown error keeps it, also in the uncaught-error report. A thrown non-`Error` value is
  wrapped with its plain text form (`<Player>`, without calling `toString()`). An uncaught
  instance of a subclass is reported as `LevelError: message`. An error raised inside a native's
  call back into scripts (for example a `sort` key function) keeps its class and trace.
- `finally` runs when the `try` block finishes normally, by an error, or by `return`, `break` or
  `continue`.
- Runtime errors raised by the VM or by engine functions (type errors, out-of-range index,
  undefined field, locked-type violation, stack overflow) are catchable `Error` values in the same
  way. The one exception is **script timeout**, which cannot be caught (section 21.6).

### 12.2 Uncaught errors

An error that escapes an engine callback (`update`, `ready`, ...) is reported with its message and
trace (`file:line` for every frame). Then (decided):

- **editor runs** (and desktop `murka run`): the game stops and shows an error screen with the
  message and trace, with a way back to the editor;
- **exported games**: the error is logged and the game continues (the failing callback is skipped
  for that frame).

Details in `docs/ARCHITECTURE.md` §6.4.

## 13. Modules

### 13.1 Import forms

```
import "enemy"                     # binds module object `enemy`; use enemy.Enemy
import "ai/pathfinding" as path    # binds `path`
from "enemy" import Enemy, spawn   # binds selected names directly
from "utils/math" import clamp as clampf
```

`import` statements are allowed only at the top level of a module.

Decided: `import "enemy"` binds the **module object** (names are used as `enemy.Enemy`);
`from "enemy" import Enemy` binds chosen names directly. A bare `import` never puts a module's names
into scope implicitly, so files cannot collide by accident.

### 13.2 Resolution

- The path is a string with `/` separators, **without** an extension in the normal case.
- It is resolved **relative to the importing file's directory** first (`"enemy"`, `"./enemy"`,
  `"../lib/util"`), then relative to the **project root**.
- Without an extension, the loader looks for `<path>.murka` and `<path>.mpl`. If **both** exist,
  that is an error (ambiguous import). With an explicit extension, only that file is used.
- The binding name for `import "a/b/enemy"` is the last path segment (`enemy`). If that is not a
  valid identifier, `as` is required.
- A module's identity is its canonical project-relative path. Each module runs **once**; later
  imports get the cached module object.

### 13.3 What a module exports

All top-level names whose name does not start with `_`. Module objects are read-only from outside
(`enemy.count = 5` is an error; modules change their own state through functions).

### 13.4 Import cycles

Cycles are allowed (games often have `Player` and `Enemy` that refer to each other). The module
object is registered **before** its top-level code runs, so a cyclic `import "x"` gets the
partially initialized module. Accessing a name that is not defined yet is a runtime error that
names the cycle. `from "x" import Name` inside a cycle fails at import time if `Name` is not defined
yet. Using names inside functions (which run later) always works.

### 13.4.1 Resolved in M4

- **Compile before run**: loading a module first compiles it and every module it imports,
  directly or not (imports are top level only, so all of them run). Compile errors of all those
  files are reported together and nothing runs; the first error of an imported file carries a
  note pointing at the import. Import paths are resolved at compile time: a missing module, an
  ambiguous `.murka`/`.mpl` pair or a path that leaves the project folder is a compile error of
  the importing file.
- **Paths**: `/` separators only; no leading `/`, no empty segments, no `\`, no control
  characters (`invalid module path: it contains a control character`; the path is not printed
  back). A malformed path is reported once, by the compiler, and is the only error of its
  import (no extra binding-name or "cannot find" error). Loaders that read real folders refuse
  files whose real path (after symbolic links) is outside the project folder (`murka script`:
  `cannot read module 'x.murka': the file is outside the project folder (...)`). A path starting
  with `./` or `../` is only relative to the importing file (no project-root fallback). `..`
  may not leave the project folder. The binding name of `import "a/my-mod"` must be a valid
  identifier, otherwise `as` is required (compile error). `from ... import _x` is a compile
  error.
- **Identity**: the canonical project-relative path with its extension (`lib/util.murka`), so
  `import "lib/util"` and `import "./lib/../lib/util.murka"` are the same module.
  `<module lib/util.murka>` is how a module prints.
- **Exports** are the module-level variables (including import bindings) whose names do not
  start with `_`. Reading a private name from outside is a runtime error; so is assigning to
  any module member (`cannot assign to 'count' of module 'util.murka': modules are read-only`).
- **Cycles**: "not defined yet" means the variable's declaration (any store to it) has not run;
  this is checked only while the module is still loading. The error names the cycle:
  `'Thing' is not defined yet: module 'a.murka' is still loading (import cycle: a.murka ->
  b.murka -> a.murka)`. `from` imports do the same check at import time.
- **Failures**: a module whose top-level code raises an error is forgotten (loading it again runs
  it again; its compiled code is reused) and its module object is marked failed. A module that
  imported it in a cycle and finished loading keeps the failed object: reading its names raises
  `module 'a.murka' failed to load (its top-level code raised an error)`.
- **Traces**: an error in an imported module's top-level code keeps the frames of the importing
  modules' top-level code, so the trace shows the import chain (`at main.murka:2 in <module>`).
- The script timeout covers one host call, including the top-level code of every module it
  imports. Imports nest like native re-entry (`VmConfig::max_native_depth` levels).

### 13.5 Scripts attached to nodes

A script file attached to a node (in a `.mscn` file) is a module. The class used for the node is:
the class named in the scene file (`class = "Player"`), or, if not named, the **only** top-level
class in the file that extends an engine node class. Zero or several candidates is a load error.

### 13.6 The project index

Before a module is compiled, the VM reads **every source file of the project** once (the
loader's `SourceLoader::list`, section 17) and keeps a summary of each: its classes (name,
parent, members), its `global` declarations, how its imports resolve, and the names given to the
host's name-defining calls (section 4.6). Files are parsed with the normal parser and only the
summary is kept; parsing is cheap compared to compiling, and the summary sees exactly what the
compiler sees. A file that does not parse is left out (its errors appear when it is compiled).
The files being compiled replace their entries with the text that is compiled.

The compiler uses the index for members of parent classes in other files (section 9.4), known
names (section 4.6) and globals (section 4.5). The index is built on first use and rebuilt after
`Vm::set_loader`, `Vm::host_info_mut` or `Vm::refresh_project_index`; `Vm::project_index()`
gives it to the host (`classes()`, `object_names()`, `sound_names()`, `paths()`), for example to
find the file of a class for `create.class.Player`. A loader that lists nothing (the default)
gives an index of the modules compiled together, as before. `murka script` lists the files of the
project only when `--root` is given; a single file is not a project.

## 14. Built-in prelude (language core)

Always available, can be shadowed by module or local names:

`print(...)`, `input(prompt = "")`, `len(x)`, `str(x)`, `int(x)`, `float(x)`, `type(x)`,
`range(...)`, `assert(cond, msg)`, `wait(seconds = 0)` (§21.4), `Error`, and the core library modules `math` (with `pi`,
`sqrt`, `sin`, `floor`, `clamp`, `lerp`, ...), `string` helpers, and `random` (seedable).

`math.min`/`math.max` take several numbers or one list of numbers (`math.max(scores)`; an empty list is an error), return the first of equal arguments and NaN if any argument is NaN; `math.clamp` returns NaN for a NaN value and raises `clamp bounds must not be nan` for a NaN bound. `len(range(...))` raises `range is too long` if the count does not fit in an int (iteration still works).

`input(prompt)` is console input: it prints the prompt (no newline), reads one line from the
host's input source and returns it without the line ending, or `nil` at the end of the input or
when the host has no input source. It works in `murka script` (standard input) and later in the
editor console; games use on-screen input instead.

Engine modules and engine classes are added to the prelude by the engine (section 24). Their names
are not part of the language spec.

## 15. Grammar (EBNF sketch)

```
module       = { statement } ;
statement    = var_decl | const_decl | func_decl | handler_decl | class_decl | import_stmt
             | global_decl | if_stmt | while_stmt | for_stmt | try_stmt | every_stmt
             | "return" [ expr ] | "break" | "continue" | "throw" expr
             | assignment | command_call
             | expr ;                    (* expr: a call, a member access or a name, §6.2 *)
block        = { statement } ;
var_decl     = "var" NAME [ ":" type ] [ "=" values ] ;
const_decl   = "const" NAME [ ":" type ] "=" values ;
global_decl  = "global" [ "const" ] NAME [ ":" type ] [ "=" values ] ;  (* top level only *)
values       = expr { "," expr } ;                       (* several values: one list *)
func_decl    = "func" NAME "(" [ params ] ")" block "end" ;
handler_decl = [ "func" ] EVENT [ "." "class" ] "(" [ STRING { "," STRING } ] ")" block "end" ;
                 (* with func: a STRING right after "(" or ".class"; without func (M16): EVENT
                    is a host event the file does not declare, "()" only for back() or in a
                    class body; top level or class, §8.1 *)
every_stmt   = "every" expr [ UNIT ] "do" block "end" ;
                 (* "every" and UNIT (ms | s | m | h) are contextual words, §7.7 *)
command_call = callee arg_start [ UNIT ] { "," expr } ;
                 (* M16, §6.2: a whole statement; arg_start is an expr whose first token can
                    start a value (table in §6.2); UNIT only when callee is the name wait *)
callee       = NAME | postfix "." member_name | "super" "." member_name | "global" "." NAME ;
params       = param { "," param } [ "," ] ;
param        = NAME [ ":" type ] [ "=" expr ] ;
class_decl   = "class" NAME [ "extends" qualname ] { member } "end" ;   (* top level only *)
member       = var_decl | const_decl | func_decl | handler_decl | every_stmt | NAME "=" values ;
import_stmt  = "import" STRING [ "as" NAME ]
             | "from" STRING "import" NAME [ "as" NAME ] { "," NAME [ "as" NAME ] } ;
if_stmt      = "if" expr "then" block { "elif" expr "then" block } [ "else" block ] "end" ;
while_stmt   = "while" expr "do" block "end" ;
for_stmt     = "for" NAME [ "," NAME ] "in" expr "do" block "end" ;
try_stmt     = "try" block [ "catch" [ NAME ] block ] [ "finally" block ] "end" ;
assignment   = target { "," target } ( "=" | augop ) expr { "," expr } ;
target       = NAME | postfix "." member_name | postfix "[" expr "]" | "global" "." NAME ;
type         = qualname ;
qualname     = NAME { "." NAME } ;
expr         = (* precedence climbing, table in 6.1 *) ;
postfix      = primary { "(" [ args ] ")" | "[" expr "]" | "." member_name } ;
member_name  = NAME | KEYWORD ;                          (* create.class, §2.3 *)
primary      = literal | NAME | "self" | "super" "." member_name | "global" "." NAME | "(" expr ")"
             | list_lit | map_lit | fstring | "func" "(" [ params ] ")" block "end" ;
map_lit      = "{" [ map_entry { "," map_entry } [ "," ] ] "}" ;
map_entry    = ( NAME | STRING | INT | FLOAT | "true" | "false" | "[" expr "]" ) ":" expr ;
```

Rules not captured by the grammar: augmented assignment allows one target and one value; with
several targets the counts must be equal (one target with several values makes a list, §7.1); an
assignment to `object.property.smooth` is a smooth change (§7.1.1); an expression statement must
be a call, a member access or a name (§6.2); `NAME` accepts letters of any language (§2.2); the
order of checks at the start of a statement is: keywords, `every`, an event header, declaration
habits (`let x`), then an expression, an assignment or a command call.

## 16. Not in v0.1 (reserved or later)

Coroutines/`await`/`yield` as language features (the VM has fibers and `wait`, section 21.4,
but scripts cannot create or resume fibers themselves), `match`, `enum`, signals in the language, static methods (with a syntax other than
`static`),
operator overloading for user classes, typed containers, return types, named and variadic
arguments, iterator protocol for user classes, format specifiers. (Unicode identifiers came in
M16, §2.2.)

### 16.1 Approved changes for the engine API (to implement)

`docs/engine-api.md` §20 needs these changes; the user approved them (2026-11, decisions E1–E11 in
`engine-api.md` §22). The sections above describe the language as implemented and stay valid until
a change is implemented; each change then updates its section.

**Implemented in M4.5** (moved into the sections above): part A — L6 one target with several
values (§7.1), L7 smooth changes (§7.1.1), L8 event handler declarations (§8.1, §24.8), L9
keywords as member names (§2.3), L10 `global` (§4.5, §24.8), L11 `static` unreserved (§2.3), L12
statement-level calls (§6.2), L13 camelCase core names (§9.3, §10.1, §11.2, §21.3); part B — L1
project index (§13.6), L2 known object and sound names (§4.6), L3 optional `self` (§4.1, §9.4),
L4 default base class (§9.3), L5 class-body property lines (§9.5), L16 callbacks never hide
built-ins (§8.2), see also §24.9. **Implemented in M4.6**: L14 fibers and `wait(seconds)`
(§14, §21.1, §21.4, §21.6, §24.10). **Implemented in M5**: L15 compile-time range checks
(§24.11). All approved changes are implemented.

**Approved and implemented in M16** (`docs/m16.md`, answers 109–121, 2026-12-17/18): Unicode
names with look-alike hints (112a, §2.2), calls without parentheses with values and units in
`wait` (110b, 116a, 117a, §6.2), event handlers without `func` (113a, §8.1), `every` timers at the
top level, in `ready()` and in class bodies (114a, 118b, 119a, §7.7), bare `body.shape` words
(111a, §2.3, engine-api.md §10.2). Engine side: groups (115a, engine-api.md §5.5), Cyrillic scene
and file names (120a, 121a; engine-api.md §22.18).

---

# Part II — Compiler and VM

## 17. Pipeline and crate API

```
source text ─► Lexer ─► Parser ─► AST ─► Resolver ─► Compiler ─► FunctionProto ─► VM
                                   ▲        (scopes, locals,     (bytecode, constants,
     visual scripts (future) ──────┘         upvalues, types)      line table)
```

- **The AST is the contract between front-ends and the compiler.** Visual scripts will build the
  same AST (with source locations that point at graph blocks instead of text lines), so they get the
  same resolver, type checks, compiler and VM. Nothing after the parser looks at tokens or text.
- `murka-lang` has **no dependency** on any engine crate. It exposes roughly:

```rust
// Interface sketch only; names may change during implementation.
pub struct SourceId(u32);
pub struct SourceLoc { pub source: SourceId, pub line: u32, pub col: u32 }

pub fn parse(source: SourceId, text: &str) -> Result<ast::Module, Vec<Diagnostic>>;
pub fn compile(module: &ast::Module, env: &CompileEnv) -> Result<ModuleProto, Vec<Diagnostic>>;

pub struct Vm<H> { /* heap, fibers, modules, prelude, natives for host type H */ }
impl<H> Vm<H> {
    pub fn new(config: VmConfig) -> Self;
    pub fn register_native_module(&mut self, name: &str, module: NativeModule<H>);
    pub fn register_native_class(&mut self, desc: NativeClassDesc<H>) -> NativeClassId;
    pub fn load_module(&mut self, host: &mut H, path: &str) -> Result<GcRef, ScriptError>;
    pub fn call(&mut self, host: &mut H, f: Value, args: &[Value]) -> Result<Value, ScriptError>;
    pub fn call_method(&mut self, host: &mut H, obj: Value, name: Symbol, args: &[Value])
        -> Result<Value, ScriptError>;
    pub fn root(&mut self, v: Value) -> RootHandle;          // keep alive from host
    pub fn collect_garbage_if_needed(&mut self);
}
```

The VM is generic over the host type `H` (the engine context). Native functions receive
`&mut H`, so engine code is type-safe without downcasting, and language tests use a tiny test host.
Module source loading goes through a host-provided `SourceLoader` trait (the engine plugs in its
virtual file system; tests use an in-memory map).

Resolved in M4: `SourceLoader` has `load(path)`, `exists(path)` (used to resolve imports) and
`display_name(path)` (the name diagnostics show); paths are project-relative and normalized.
M4.5 adds `list()` (every source file of the project, for the project index of §13.6; the
default lists nothing; `MemoryLoader` lists its files).
`Vm::load_module(host, path)` takes a project-relative path with or without extension;
`Vm::run_source(host, name, text)` resolves imports relative to `name`. `murka script` uses the
script's folder as the project root, or `--root <dir>`. Engine registration is
`register_native_class(desc) -> Result<NativeClassId, String>` and
`register_native_module(desc, handle) -> Result<Value, String>` (section 24.7).

## 18. Value representation

```rust
#[derive(Clone, Copy)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Obj(GcRef),        // GcRef = u32 index into the heap (see 19)
}
```

- A plain Rust enum: 16 bytes on both 64-bit and 32-bit targets (i64/f64 are 8-byte aligned on
  armv7 too). It is `Copy`, safe, and easy to debug.
- **Rejected: NaN-boxing.** It would make values 8 bytes, but it cannot hold a full `i64`, it needs
  `unsafe` pointer tricks that behave differently on 32-bit and 64-bit targets, and it makes the
  code harder for the team to maintain. The gain does not justify the risk at this stage.
- Room for later: small immutable engine value types (for example a 2D vector of two `f32`) can be
  added as extra unboxed variants without growing the enum past 16 bytes. Whether to do that depends
  on the engine API (pending user examples).

## 19. Heap and garbage collection

- **Heap**: an arena `Vec<Slot>` with a free list. `GcRef(u32)` is an index. Debug builds also keep a
  generation counter per slot and check it, so a stale reference panics immediately instead of
  reading the wrong object.
- **Objects** (`enum Object`): `String`, `List`, `Map`, `Closure`, `Upvalue`, `Class`, `Instance`,
  `BoundMethod`, `Module`, `NativeFunction`, `NativeObject`, `Range`, `Iterator`, `Fiber`.
  Function prototypes are immutable compiler output kept in `Rc<FunctionProto>` outside the GC heap;
  their string constants are interned into the heap when a module is loaded.
- **Collector**: precise, non-moving, stop-the-world **mark and sweep**.
  - Roots: every fiber's value stack and call frames, open upvalues, loaded modules, the prelude,
    and **host roots** (`RootHandle`s: the engine roots every script
    instance attached to a node in the scene tree, pending callbacks, timers, ...).
  - Trigger: allocation debt. When bytes allocated since the last collection exceed
    `max(min_heap, live_bytes_after_last_gc × growth_factor)`, a flag is set.
  - **Safe points only**: collection runs at instruction boundaries inside the VM (calls, backward
    jumps, returns) when the flag is set, or when the engine calls `collect_garbage_if_needed()` at
    the end of a frame. It **never runs inside a native function**, so native code can allocate
    temporaries without rooting them. Exception: while a native calls back into the VM
    (`vm.call`), collections can happen; the native's arguments stay rooted (they are on the
    stack), anything else it still needs must be rooted (`list.sort(key)` does this).
- Strings: immutable, store UTF-8 bytes, a cached hash, a cached character count and an "ASCII only"
  flag. Identifiers, field names and string constants are interned (`Symbol` = interned string),
  so field and method lookup compares integers. Strings made at runtime are interned only when used
  as map keys or field names. The intern table is **weak** (not a root): an interned string lives
  while something references it (a module constant, a map key, the VM's method names), so games
  that build many distinct keys over time do not leak them.
- Expected heap sizes for 2D games are a few MB, so full mark-and-sweep pauses should stay well
  under a millisecond on phones. If profiling shows long pauses, the next step is incremental
  marking with a write barrier; the arena design allows it without changing the `Value` type.
- **Rejected**: `Rc<RefCell<...>>` (leaks reference cycles, which games create constantly:
  parent ↔ child, enemy ↔ target), the `gc-arena` crate (correct but its branded-lifetime API is
  hard to work with and would leak into the engine), raw-pointer GC (fast but `unsafe`-heavy).

## 20. Bytecode

### 20.1 Stack VM (decision)

MurkaPL uses a **stack-based** VM.

Reasons:

- The compiler is much simpler (no register allocation), which matters for correctness and for the
  team's velocity; the visual-scripting front-end reuses it unchanged.
- Well-known reference design (clox from *Crafting Interpreters*, CPython, early Lua): easy to test,
  debug and disassemble.
- The real cost of a 2D game script is mostly engine calls (property access on nodes, physics,
  drawing), not arithmetic dispatch. A register VM would typically run 20–30% fewer instructions,
  which is not the bottleneck here.
- Bytecode is an **internal, versioned** format and v1 ships source files (section 27), so switching
  to a register VM later would not break any user project.

Rejected: register VM (Lua 5 style): faster dispatch but a harder compiler; tree-walking
interpreter: too slow on 32-bit phones and harder to make suspendable for future coroutines.

### 20.2 Instruction format

In memory, code is `Vec<Instr>`, where `Instr` is a `Copy` Rust enum of at most 8 bytes
(checked by a `const` size assertion). Operands are inline (`u8`/`u16`/`u32`/`i32`). The `match` in
the dispatch loop compiles to a jump table; no manual byte decoding is needed. A separate,
explicit binary encoding is used only for the `.mbc` file (section 27).

Instruction groups (sketch, not final):

| Group | Instructions |
|-------|-------------|
| Constants | `Nil`, `True`, `False`, `SmallInt(i32)`, `Const(u32)` |
| Stack | `Pop`, `Dup`, `Swap` |
| Variables | `GetLocal(u16)`, `SetLocal(u16)`, `GetUpvalue(u16)`, `SetUpvalue(u16)`, `GetModule(u32)`, `SetModule(u32)`, `GetPrelude(u32)`, `CloseUpvalues(u16)` |
| Type locks | `CheckType(u32)` (type id from the proto's type table; converts int to float for `float`) |
| Fields/index | `GetField(Symbol)`, `SetField(Symbol)`, `GetIndex`, `SetIndex`, `GetSuper(Symbol)` |
| Arithmetic | `Add`, `Sub`, `Mul`, `Div`, `IDiv`, `Mod`, `Pow`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `BitNot`, `Shl`, `Shr` |
| Compare | `Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`, `Is`, `In`, `Not` |
| Control | `Jump(i32)`, `JumpIfFalse(i32)`, `JumpIfTrue(i32)`, `JumpIfFalseKeep(i32)` / `JumpIfTrueKeep(i32)` for `and`/`or` |
| Calls | `Call(u8)`, `Invoke(Symbol, u8)` (method call without creating a bound method), `SuperInvoke(Symbol, u8)`, `Return`, `ReturnNil`, `DefaultArg(u16, i32)` |
| Closures | `Closure(u32)` (proto index; upvalue capture list is in the proto) |
| Containers | `NewList(u32)`, `NewMap(u32)`, `BuildString(u32)` (f-strings) |
| Iteration | `IterInit`, `IterNext(u8 vars, i32 exit)` (fast paths for list, map, range, string) |
| Classes | `MakeClass(u32)` (class proto: name, field list with lock types, a `Name.<fields>` initializer function, methods, constants; superclass value and constant values on the stack), `IsType(tag)`, `IsInstance`. `GetSuper`/`SuperInvoke` find the lexically enclosing class through its module variable, pushed above the arguments |
| Errors | `TryBegin(i32 handler)`, `TryEnd`, `Throw` |
| Modules | `Import(u32)` (index into the module's import table, resolved by the VM before the module runs), `ImportName(Symbol)` |
| Host | `GetHostName(Symbol)` (a known host name, engine-api.md §2) |

`finally` blocks are compiled by duplicating the finally code at each exit path (normal end,
`return`, `break`, `continue`) plus once in the error handler. Simple and fast; code size is not a
concern. (A function is limited to 4 Mi instructions, so finally blocks nested inside finally
blocks dozens of levels deep fail with "function is too large to compile".)

### 20.3 Function prototypes

`FunctionProto { name, source: SourceId, arity, param_locks, default_count, local_count,
upvalues: Vec<UpvalueDesc>, constants: Vec<Constant>, code: Vec<Instr>, lines: LineTable,
local_names (debug), max_stack }`. The line table is run-length encoded
`(first_instr, line, col)` entries.

`ModuleProto` holds the top-level proto, nested protos, class protos and the module's symbol list.

## 21. Execution

### 21.1 Fibers and call frames

```rust
struct Fiber {
    stack: Vec<Value>,          // growable value stack
    frames: Vec<CallFrame>,
    open_upvalues: Vec<GcRef>,  // sorted by stack slot
    handlers: Vec<TryHandler>,  // active try blocks: frame depth, stack height, handler ip
}
struct CallFrame { closure: GcRef, ip: u32, base: u32 }
```

- Frames refer to stack slots by **index**, never by pointer, so the stack can grow safely.
- Call depth limit (default 1000, configurable) raises a catchable "stack overflow" error before the
  Rust stack is at risk. Native → script → native re-entry uses a nested dispatch loop and counts
  toward the limit.
- Resolved in M4.6: a VM has many fibers (section 21.4). The running one is `Vm::fiber`, so the
  dispatch loop reads the stack and frames exactly as before (no per-instruction cost); a
  resume swaps the fiber in and out (a move of a few `Vec` headers). The host's plain calls
  (`Vm::call`, `load_module`, ...) run on the **root fiber**, which is empty between calls.
  Native re-entry runs on the fiber of the native's caller. The call depth limit counts per
  fiber.
- Open upvalues record the fiber they point into (`Upvalue::Open(fiber, index)`): a closure
  made on one fiber may be called on another while the first is suspended, and both see the
  same variable. When a fiber ends or is cancelled its open upvalues are closed.

### 21.2 Closures and upvalues

Lua-style: an upvalue is "open" (points at a stack slot) while the enclosing function runs and is
"closed" (moved into the upvalue object) when that function returns or a `for` iteration ends
(`CloseUpvalues`). This gives capture by reference with per-iteration `for` variables.

### 21.3 Classes, instances and lookup

- `Class { name, super: Option<GcRef>, native_base: Option<NativeClassId>, fields: Vec<FieldDesc>,
  field_index: Map<Symbol, u16>, methods: Map<Symbol, Value>, constants: Map<Symbol, Value>,
  callback_mask: u32 }`. Field slots are laid out base class first; a subclass appends its fields.
- `Instance { class: GcRef, fields: Vec<Value>, native: Option<NativeHandle> }`.
- `obj.name` lookup order: (1) instance field slot, (2) method (gives a bound method),
  (3) class constant, (4) if the class has a native base: the native class's properties and
  methods, (5) error "X has no field or method 'name'". Name clashes between levels are rejected
  when the class is created (section 9.3), so the order never hides anything.
- `callback_mask` records at class creation which engine callbacks the class defines (for example
  `update`), so the engine never calls into the VM for nodes whose script has no such method.
  Bits follow `vm::CALLBACK_NAMES` (`ready`, `update`, `physicsUpdate`, `draw`, `input`,
  `pressed`, `hold`, `released`, `collision`).
- Resolved in M4.5: a class also has a **handler table** (§8.1): its parent's entries, then its
  own, each with the handler's declaration and its method.
- Resolved in M3: a class copies its parent's fields, methods and constants when it is created,
  so lookups never walk the chain. Construction runs as frames of the dispatch loop (one per
  field initializer, then `init`), not as nested native calls. `Error` is a class of the core
  library (written in MurkaPL, compiled when the VM is created).
- Inline caches for `GetField`/`Invoke` are a later optimization; the symbol-keyed maps are
  correct first.
- Resolved in M4: a class object has a kind: script, engine (native) or engine module. Engine
  methods and constants live in the engine class object like script ones (so lookup step 2 and
  3 find them, and script subclasses copy them); engine properties are looked up in step 4,
  then the class's dynamic member hook. `Instance.native` holds the engine class id and handle.

### 21.4 Fibers and `wait` (M4.6)

`wait(seconds)` (`docs/engine-api.md` §9) pauses the running piece of code and lets the game go
on; after the time it continues on the next line. It is a prelude native:

- `wait`, `wait()` and `wait(0)` wait until the next frame; `wait(2)` and `wait(0.5)` wait that
  many seconds (game time: the engine applies `game.timeScale` and `game.paused`). The call's
  value is `nil`. Since M16 `wait 2` works too (a call without parentheses, §6.2), and only that
  form takes a unit: `wait 500 ms`, `wait 2 s`, `wait 1 m`, `wait 1 h`. The parser converts a
  number literal (`wait(0.5)`); any other value goes through a hidden native first (`<wait
  unit>`, like `<every>`: no script can name it), which checks that it is a number, so `wait nil
  ms` is `wait() expects a number of seconds, got nil` with the usage of `wait`. The `wait` native
  always gets seconds.
- A negative time (`wait() cannot wait a negative time (-1 seconds)`), NaN (`wait() expects a
  number of seconds, got nan`), infinity (`wait() needs a finite number of seconds`) and
  non-numbers (`wait() expects a number of seconds, got string`) are catchable runtime errors.
- `try`/`catch`/`finally` blocks, locals, loops and the call chain all survive a wait.

**Where code can wait.** The host runs every entry that may wait on its own **fiber** (the engine:
the scene script's top level, `ready()`, each event handler call; `murka script`: the file's top
level). Code called from there (functions, methods, constructors) may wait. A fiber suspends
only in its own outermost dispatch loop. As in Lua, it cannot suspend across a native call frame
(the native's Rust stack cannot be saved), so these are runtime errors at the `wait` call:

| Where | Message |
|-------|---------|
| a function called by a native (a `sort` key function, `toString` called by `str()`, an engine method calling a script override) | `wait cannot be used in a function that is called by a built-in function (such as a sort key function or toString)` |
| the top-level code of an imported file (also `Vm::load_module`/`run_source`) | `wait does not work while a file is being imported` |
| an entry the host marked with `Vm::without_wait` (`update(dt)`, `physicsUpdate(dt)`, `draw()`, `input(event)`) | the host's message, e.g. `wait does not work in update(dt); use a timer or call a function from ready()` |
| a plain host call (`Vm::call`) | `wait cannot be used here: this code was not started as a fiber` |

A host reason wins over the nested-call rule (a sort key function inside `update` reports the
`update` message).

**Scheduling is the host's.** `Vm::resume` returns `Suspended(WaitRequest { seconds })`; the host
decides when to resume (the engine wakes fibers in the ANIMATE step of a frame; `murka script`
sleeps, at least one 60 Hz frame). Several fibers may run the same function at once (an event
handler started again while an earlier run waits), each with its own locals.

**Cancelling.** The host gives each fiber an opaque owner tag (`FiberOwner`, e.g. an object or
scene id) and cancels fibers one by one or by owner when the object is destroyed or the scene
ends. A cancelled fiber is dropped at once: **its `finally` blocks do not run** (engine-api.md
§9). Closures that captured its locals keep the last values. A fiber cancelled while it runs (a
native cancels its own caller, e.g. an object destroys itself in its handler) goes on until its
next `wait` and is dropped there; its `resume` returns `Cancelled`.

**Module fibers.** `Vm::spawn_module`/`spawn_source` run a module's top-level code on a fiber.
The module is registered at once and stays "loading" while its code waits (an importer sees the
names defined so far; others are an import-cycle style "not defined yet" error); it is loaded
when the fiber finishes or is cancelled and is forgotten if the fiber fails.

**Timers (`every`, M16, §7.7).** The VM only checks the time and passes `(owner, seconds, closure)`
to the host's timer hook (`Vm::set_timer_hook`, like `set_tween_hook`; without a hook: `every
cannot run here`). The engine (`murka-core` `script/hooks.rs`) keeps a timer list per scene
`{ owner, interval, due, body, fiber, runs }`. The ANIMATE step handles the frame's events in
game-time order: the `wait` fibers due by now are woken by wake time (equal times in the order
they started waiting), and before each one the timers due at or before its wake time run; after
the last fiber the timers due by now run. Timers run in the order they were made: each run is a
new fiber of the timer's owner (`spawn_call`), resumed at once; a result of `true` (`break`)
removes the timer; a run is skipped while the previous one still exists (waits); at most 10 runs
per timer per frame (`MAX_TIMER_RUNS`, counted over the whole frame), then `due = now +
interval`. So a timer due at the same time as a wake runs first (`every 250 ms` + `wait 2 s`
counts 8). Destroying the owner or ending the scene removes its timers and cancels their running
fibers (as `cancel_owner` does for fibers). The timer hook refuses a new timer when 10 000 are
running (`MAX_TIMERS`, §7.7).

**GC.** Suspended and not yet started fibers are roots (their stacks, frames, open upvalues and
start values). Values a fiber returns or the `Error` object of a failed fiber are not rooted.

### 21.5 Type locks at runtime

The compiler emits `CheckType(type_id)` before every store into a locked local, module variable or
parameter (parameters are checked in the function prologue), unless it proved the type statically.
Locked fields are checked by `SetField` itself (the field descriptor carries the lock), because the
compiler usually cannot know which class `obj` is. The check for `float` also performs int-to-float
conversion.

### 21.6 Script timeout

To protect the editor from `while true do end`, the VM counts instructions on backward jumps and
calls. Every N (for example 65 536) it checks a deadline set by the host for the current top-level
call. Exceeding it raises a "script timeout" error.

Decided values: **5 s** per top-level call (one engine callback, one module's top-level code, or
one resume of a fiber: the time a fiber spends waiting does not count) in
**editor runs** and desktop `murka run`; **disabled in exported games**. The check is cheap (one
counter decrement per backward jump or call) and costs nothing when disabled (the host sets no
deadline).

The timeout error is **not catchable** by `try`/`catch` (otherwise `while true do try ... catch
end end` would defeat it): it unwinds the whole top-level call, skipping `catch` and `finally`
blocks, and is reported as an uncaught error (section 12.2).

Resolved in M3: the host sets the limit with `VmConfig::script_timeout` (or
`Vm::set_script_timeout`); the deadline starts when a call from the host enters the VM (native
re-entry belongs to the same call). The clock is read every `VmConfig::timeout_check_interval`
backward jumps and calls (65 536). The error has `ScriptError::catchable == false`. `murka
script` uses 5 s unless `--no-timeout` is given. Resolved in M4.6: `Vm::resume` starts a new
deadline for each resume, so `while true do ... wait(1) end` never times out, while a loop
without `wait` times out in its resume and ends the fiber.

## 22. Diagnostics

All compile errors and runtime errors use one structured type:

```rust
pub struct Diagnostic { severity: Severity, loc: SourceLoc, len: u32, message: String,
                        notes: Vec<(SourceLoc, String)> }
pub struct ScriptError { error_value: Value, message: String, trace: Vec<TraceEntry> }
pub struct TraceEntry { function: String, loc: SourceLoc }
```

Text rendering (desktop CLI and logs):

```
scripts/player.murka:12:20: error: undefined name 'spead' (did you mean 'speed'?)
   12 |         self.x += spead * dt
      |                   ^^^^^
```

```
runtime error: cannot add int and string
  at scripts/player.murka:14 in Player.update
  at scripts/main.murka:3 in <module>
```

The editor receives the structured form (as JSON over JNI) and jumps to the line. `SourceId` maps to
a project-relative path; for future visual scripts it maps to a graph file, and `line`/`col` to a
block id.

The compiler reports as many errors as it can per file (it recovers at statement boundaries), up to
a limit: 50 errors per file, then one final `too many errors; stopping` error (the lexer and
parser share one cap; the compiler runs only if parsing succeeded and has its own). A runtime
error trace shown as text elides the middle of a long trace (the first 10 and last 10 frames are
kept, with `... N more frames ...` between); the structured `ScriptError.trace` keeps every frame.

### 22.1 Hints for beginners (M8.5)

Errors teach the API. Under the snippet a diagnostic (`Diagnostic::hints`) or an uncaught runtime
error (`ScriptError::hints`) may show up to 6 hint lines, indented by two spaces:

```
main.murka:1:7: error: 'random' is a module, not a function
    1 | print(random(100, 400))
      |       ^^^^^^
  usage:
    random.int(min, max)  # whole number from min to max
    random.float()        # number from 0 to 1
    random.choice(list)   # random item of a list
  example: var n = random.int(100, 400)
```

- **One source of truth: the API docs** (`murka_lang::docs`). Every native function, module,
  module member, built-in method, engine class method and property and handler event has a
  `Doc { name, kind, usage, summary, example, variants, notes, aliases, split }`, keyed by the
  qualified name (`print`, `math.round`, `list.push`, `string.upper`, `create.Text`,
  `GameObject.alpha`, `Texture.scale`, `handler.pressed`). The tables are `static` arrays next
  to the registration code (`stdlib.rs`, `corelib.rs`, `methods.rs`; `murka-core`
  `script/docs.rs`) and are added with `Vm::add_docs`; `HostInfo::docs` holds the index, so the
  compiler and the VM use the same data (and the editor can, for autocomplete). Parameter names
  come from the usage (`argument 5 (color)`). `param.<name>` entries (`DocKind::Param`) explain
  how to write a kind of argument (a color). A test per crate asserts `Vm::undocumented()` is
  empty, so a new native cannot forget its doc.
- **Compile time** (the compiler knows the prelude, `HostInfo::functions` and
  `HostInfo::builtin_modules`, filled by `Vm::set_prelude`): wrong argument counts of calls that
  surely mean a built-in (`len()`, `math.min()`, `create.Text(...)` with 8 values, `scene.switch`
  alone), calling a module (`random(1, 6)`), unknown members of built-in modules and of engine
  modules without dynamic members (`math.rond`, `camera.zom`; `create.X` stays a run-time check),
  undefined names that are module members or their aliases (`round` → `math.round`, `randint` →
  `random.int`) or close to a documented built-in (`rgb` → `RGB`), smooth changes without the
  time, unknown or wrong handler forms (the event's usage), code in a class body (a `func
  ready()` example), a missing `then`/`do`/`end` (an example) and `=` in a condition ("use
  '==' to compare"). These were run-time errors before M8.5.
- **Run time**: native arity errors and argument errors (natives return
  `RuntimeError::bad_argument(n, expected, got)` or mark errors `with_usage()`; the VM names the
  parameter and adds the usage: "argument 5 (color) of create.Text() must be a color, got int"),
  script function arity errors (`usage: f(a, b = ...)`), calling a module or a non-function,
  unknown members of objects, classes, modules and built-in values (up to three close matches
  by edit distance or alias, `opacity` → `alpha`, with their usage), wrong engine property
  values and wrong smooth value counts.
- When too many arguments are given to a function with a parameter whose `param.*` doc is
  `split` (a color written as three numbers), its note is shown.
- **Common mistakes** (`DocKind::Mistake`, entries `mistake.<scope>.<word>` in the same doc
  tables; the scope is `name` for an undefined bare name, `list` / `string` / `map`, a module
  such as `math`, or an engine class such as `GameObject`, also inherited): the error says
  what to write instead of a "did you mean" guess, with the right usage and an example:
  `True`/`False`/`None`/`null`/`undefined` → `true`/`false`/`nil`, `toString(5)` /
  `tostring` / `to_string` → `str(5)`, `x.length` / `x.size()` / `x.len()` → `len(x)`,
  `s.contains("a")` → `"a" in s` or `s.find("a")`, `math.pow` → `a ** b` (`^` is xor),
  `A.destroy()` → `destroy.object("A")`, `A.hide` → `A.alpha = 0`.
- **Edit-distance guesses** count a swap of two neighbors as one edit and need a close
  match: distance 0 for names of up to 2 characters, 1 up to 4, 2 otherwise (a case-only
  difference always counts). `Nope` suggests nothing (not `type`), `size` not `slice`, `pow`
  not `cos`. Aliases of prelude functions count too (`rgb` → `'RGB'`).
- **Habits from other languages** are errors that name the MurkaPL way, and the parser
  then reads the code as if it was written that way, so the rest of the file gives no
  follow-up errors: `~=`, `!==` → `!=`; `===` → `==`; `..` → `+` or an f-string; `x++` /
  `x--` at the end of a statement → `x += 1` / `x -= 1`; `//` at the start of a line or
  after `then`/`do`/`else`/`end`/`:`/`;` (where nothing can be divided) → a `#` comment;
  `def`/`function`/`fn`/`fun`/`sub`/`void name(...)` and `local function` → `func`;
  `let`/`local`/`my`/`dim`/`auto name` → `var`, `int`/`float`/`string`/`bool name` → `var
  name: type`; `class P(Base)` / `class P : Base` / `class P < Base` → `class P extends
  Base`; `else if` → `elif` (an extra `end` in the column of the `if`, from the nested
  form, is taken as its end); `elseif`/`elsif` inside an `if` → `elif`; `:` after a
  condition → `then`/`do`; `else:` and `def f():` lose their `:`. A stray `else`/`elif`
  after the `end` explains where they belong.
- **Cascades**: after an unterminated string or f-string `{` (the lexer's "fatal"
  errors) the parser's errors after it and its block-structure errors are dropped; a
  parser error later on the line of any lexer error is dropped too; errors about the
  block structure (a missing `end`, a stray `end`, `else`, ...) are listed after the
  other errors, since they are usually caused by them. Inside an f-string expression that
  never ends, only the missing `}` is reported.
- **Engine callbacks with wrong parameters** (`HostInfo::callback_params`: `ready()`,
  `update(dt)`, `physicsUpdate(dt)`, `draw()`, `input(event)`; top-level functions and class
  methods) are compile errors at the header: "update takes one parameter: func
  update(dt)", "draw takes no parameters: func draw()". Default values may cover the
  difference.
- **Callback names of other engines** (`HostInfo::callback_habits`, M10): a top-level
  function or class method named like a callback this host never calls
  (`onCollisionEnter`, `_physics_process`, `FixedUpdate`, `Start`, ...) is a compile
  **warning** with the host's text ("the engine never calls 'onCollisionEnter': write func
  collision(other) ..."). A handler with an unknown event that has a `mistake.handler.<name>`
  doc (`func onCollisionEnter("A")`) is an error with that doc's summary and usage instead
  of a "did you mean" guess. `Vm::method_params(class, name)` gives a host the parameter
  names of a script method (`["event"]` for a callback with the hidden `event`), so the
  engine can call `func collision(other)` with the other object and `func collision()`
  with the event (`engine-api.md` §22.6).
- **A function used as a value** where a value is expected: a built-in function (by path,
  `random.float`, `math.floor`, `range`, when the name surely means the built-in) as a
  condition (also under `not`/`and`/`or`), an operand of an operator or the list of a
  `for` loop is a compile **warning** "random.float is a function; did you mean
  random.float()?" (not an error: a variable that may hold a function is a normal
  condition). At run time "cannot add func and int", comparisons with a function and
  "cannot iterate over func" get a note about the missing `()`.
- **A text joined with a number** (M9): "cannot add string and int" (either order; also a
  float or a bool) gets the usage `f"Score: {score}" or "Score: " + str(score)`, an example
  and a note that `+` joins two texts only. The `Error` object's message stays the same.
- **Why a value is nil**: a native that returns `nil` may call `Vm::explain_nil(message)`;
  when the very next instruction fails on that `nil` (a field read or write), the error is
  the explanation: "find.object found no object named 'Nope', so it gave nil ...",
  "touch[0] is nil: no finger is down; check touch.count first". Engine properties use
  `NativeHooks::nil_hint` as before ("event.touch is nil: this event (a 'key' event) has no
  finger ...").
- **Multi-line examples**: a doc example with line breaks is shown as `example:` and the
  indented lines (the `draw.*` examples are inside `func draw()`).
- **M16 hints** (`docs/m16.md` §1.4, §2.5, §3.6–3.7, §4.4, §5.5): look-alike letters (§2.2),
  bad characters and accent marks in names, an apostrophe in a name, `wait 2 then` (a call does
  not start a block), `x = wait 2` (missing parentheses inside an expression), a value used as a
  command (`Player.x 5` → `write Player.x = 5`), units outside `wait`/`every`, a shape word
  outside `body.shape =` (note) or hidden by a variable of yours (warning), handlers without
  `func` with a missing name or a parameter, a file with its own `pressed`, and every `every`
  mistake (§7.7). Their usage and example lines come from the docs entries (`wait`, `every`,
  `docs.shape_word.*`), so the examples show both spellings (`wait 2`, `wait(2)`).
- **No hint spam**: per file only the first 3 errors keep their hints, and the same hint block is
  not repeated. Hints are never part of the `Error` object's `message` (a script that catches the
  error sees only the message); they travel in the error's origin.
- **No cost on the hot path**: docs are looked up only while an error is built (cold
  `#[inline(never)]` functions); `RuntimeError` keeps hints and argument details in one boxed
  field, so the error type that travels through nested native calls stays small.

## 23. Standard library placement

Core library (`print`, `len`, `str`, `math`, `random`, string/list/map methods, `Error`) lives in
`murka-lang` and has no engine dependencies. `print` writes to a host-provided output sink (the
engine routes it to the log console; tests capture it).

## 24. Exposing the engine to the VM (mechanism)

This section defines **how** engine functions and objects are exposed. It deliberately does not
define **which** functions exist or what they are called (pending user examples).

### 24.1 Native functions

```rust
pub type NativeFn<H> = fn(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError>;
```

- Grouped into **native modules** (`NativeModule<H> { name, functions, constants }`) registered by
  the engine at startup. Whether engine modules are always in scope (prelude) or need an `import`
  is an API decision for later; the mechanism supports both.
- Argument checking helpers (`args.int(0)?`, `args.float_or(1, 0.0)?`) produce uniform error
  messages with the native function's name.
- A native may call back into the VM (`vm.call(host, f, args)`) for callbacks such as sort
  comparators.

### 24.2 Native classes and engine objects

```rust
pub struct NativeClassDesc<H> {
    name: &'static str,
    parent: Option<NativeClassId>,
    properties: Vec<PropertyDesc<H>>,   // name, lock type, getter, optional setter
    methods: Vec<MethodDesc<H>>,        // name, NativeFn
    constructible: bool,                // may scripts create it with ClassName(...)?
    construct: Option<fn(&mut H) -> Result<NativeHandle, RuntimeError>>,
}
pub struct NativeHandle(pub u64);       // opaque to the VM; the engine packs e.g. a node id
```

- An engine object in the VM is a `NativeObject { class: NativeClassId, handle: NativeHandle }`
  heap object, or an `Instance` whose class has a `native_base` (a script attached to the node).
- Property access on engine objects calls the getter/setter with `(&mut H, NativeHandle)`. The
  engine checks the handle (for example the generation of a node id) and raises
  "object was freed" for dead objects. The VM never holds engine pointers.
- **Identity**: the engine keeps at most one VM object per engine object (it stores the `GcRef` and
  roots it while the object lives), so `a == b` works and script state is not lost.
- The engine's class registry (in `murka-core`, see `docs/ARCHITECTURE.md`) is the single source of
  these descriptors. The same registry feeds the editor inspector, the `.mscn` loader and, later,
  the visual-scripting palette.

### 24.3 Engine-to-script callbacks

The engine calls `vm.call_method(host, instance, symbol, args)` for the callbacks defined in the
brief (`ready`, `update(dt)`, `physicsUpdate(dt)`, `draw()`, `input(event)`), guarded by
`callback_mask`. Additional engine callbacks (collisions, animation events, ...) use the same path;
their names are part of the pending engine API.

### 24.4 Engine value types

Small engine value types (vectors, colors, rectangles) are exposed as native classes with
properties, methods and optional **native operator hooks** (`add`, `sub`, `mul`, `eq`, ...) in the
class descriptor, so `a + b` can work for them without user-level operator overloading. Whether they
are immutable values or mutable objects, and their names, are part of the pending engine API.

### 24.5 Additional hooks required by the engine API (M4)

`docs/engine-api.md` §19 needs, besides 24.1–24.4: engine modules as singleton native objects with
settable properties; a dynamic member hook, a call hook and an index hook on native objects; part
objects (owner handle + part id); a host-name hook for known object names; a GC finalizer callback
for host objects that live outside the scene; and compile-time host information in `CompileEnv`
(native class members, default base class, handler event names, name-defining calls).

### 24.6 Illustrative only

```
# ILLUSTRATIVE, pending user examples: not a committed API.
func update(dt)
    if input.touching() then
        self.x += self.speed * dt
    end
end
```

### 24.7 Implemented in M4

- **Descriptors**: `NativeClassDesc<H> { name, parent, properties, methods, constants,
  constructible, construct, hooks }` (with builder methods). A property has a lock type (only the
  built-in lock types are checked by the VM, with int-to-float conversion before the setter), a
  getter and an optional setter. Methods are `NativeFn`s whose `args[0]` is the receiver.
  Members, hooks and the constructor are inherited from the parent; an inherited member cannot
  change its kind. A class without its own constructor inherits the parent's constructibility.
- **Host objects**: `Object::Host { class, native id, handle, part, owner class }`. The host
  makes them with `Vm::new_native_object(class, handle)` and parts (`obj.texture`) with
  `Vm::new_native_part` (below); natives get a `NativeRef { value, class, handle,
  part }` (also from `Vm::native_ref(value)`). Parts compare by identity and are never
  finalized. `type()` is the class name; engine module singletons print as `<module game>` and
  have `type()` `"module"`.
- **Parts** are made with `Vm::new_native_part(class, owner: NativeRef, part)` (the owner is the
  getter's receiver; a part of a part belongs to the same object). Before a part is used, the
  owner's class `is_alive` hook is checked with the handle, so parts of freed objects raise the
  owner's error (`the Sprite object was freed`); then the part class's own `is_alive`, if any.
- **Engine modules** are module classes with one host object in the prelude
  (`register_native_module`); their properties, methods and constants work like an object's.
- **Hooks** (`NativeHooks`): `get_member`/`set_member` (members not in the descriptor),
  `call` (the object is callable), `get_index`/`set_index`, `operator` (§24.4: arithmetic,
  unary `-`, `==`/`!=`; the first host-backed operand with a hook decides, including instances
  of script subclasses, so `P() + 1` with `P extends Thing` uses Thing's hook; `Ok(None)` gives
  the usual type error; containers still compare by identity), `is_alive` (checked before every
  native member, method or hook of an object: "the Sprite object was freed"), `on_create`
  (called after `Class(...)` or a script subclass creates an engine object, for identity),
  `on_construct_failed` (see Construction) and `finalize`.
- **Construction**: `Class(args)` on an engine class calls `construct(class, args)` if the class
  is constructible, then `on_create`. For a script class that extends an engine class the order
  is: the argument count of `init` is checked (a mismatch creates nothing), `construct(class,
  [])` (the arguments go to `init`), `on_create`, field initializers (base class first), `init`.
  If anything after `construct` fails (`on_create`, a field initializer or `init` raises, even
  if the caller catches the error, or `init` cannot start), the object is never returned and
  the class's `on_construct_failed(vm, host, object)` hook runs once for it, after the
  failing frames are gone (default: nothing), so the host can destroy or unroot the engine
  object. The VM object itself stays a normal value (`init` may have stored `self`), so
  `finalize` still runs when it is collected. The hook should not call scripts (after a script
  timeout such calls fail at once).
- **Finalizers**: when the VM object of an engine object (a host object that is not a part, or
  an instance with an engine base) is collected and its class has `finalize`, the handle is
  queued; the queue runs when a host call into the VM returns, or with `Vm::run_finalizers`.
- **Host names**: `HostInfo::host_names` lists names the host knows; a bare name that would be
  "undefined" compiles to `GetHostName`, which calls the hook set with
  `Vm::set_host_name_hook`. Other name resolution is unchanged (the M4.5 rules build on this).
- **Compile-time host info** (`CompileEnv::host()` → `HostInfo`): engine class and module
  member lists (filled by the VM at registration), `default_base`, `handler_events` and
  `name_defining_calls` (set by the host with `Vm::host_info_mut`; unused until M4.5).

### 24.8 Implemented in M4.5 (part A)

- **Event handlers** (§8.1): `HostInfo::handler_events` lists `HandlerEvent { name,
  min_filters, max_filters, by_class }`. `Vm::module_handlers(module)` and
  `Vm::class_handlers(class)` return `EventHandler { decl: Rc<HandlerProto>, function, owner }`
  (`HandlerProto { event, filter: Name | Class, filters, function, line }`), in source order.
  `Vm::call_handler(host, handler, receiver, event)` runs one (a class handler needs the object
  as `receiver`, a module handler takes `None`); same rules as `Vm::call`. The host keeps
  `event` values rooted while it uses them.
- **Smooth changes** (§7.1.1): `Vm::set_tween_hook(Some(f))` with a `NativeFn` that receives
  `[object, "property", [targets], seconds]`; its errors are script errors at the statement.
- **Statement-level calls** (§6.2): instruction `CallAction(text)`; host objects are callable
  when their class has a `call` hook.
- **Globals** (§4.5): one table per VM, a GC root. Each module has a table of the globals it
  uses (`ModuleProto::globals`, mapped to the VM's globals when the module object is created;
  its declarations set `const` and the lock, class names resolve in the declaring module).
  Instructions `GetGlobal`, `SetGlobal` (checks `const` and the lock), `GlobalInit` (skips the
  initializer when the global has a value) and `DefineGlobal`. Loading a module parses it and
  all its imports first, so each is compiled knowing every `global` of the others
  (`CompileEnv::with_globals`, `GlobalInfo { is_const, ty, source, span }`); declarations of
  modules compiled earlier in the VM count too (a module compiled again replaces its own).
  Host API: `Vm::globals()` (name and value of every global that has a value, in the order the
  globals became known), `Vm::global(name)`, `Vm::set_global(name, value)` (lock checked;
  constants and unknown names are errors; the declaration then keeps the value),
  `Vm::reset_globals()` (all values removed, declarations kept) and
  `Vm::global_declarations()`.

### 24.9 Implemented in M4.5 (part B)

- **`HostInfo`** (set with `Vm::host_info_mut`): `default_base` (the engine class of classes
  without `extends`, §9.3; it must be a prelude engine class), `name_defining_calls`
  (`NameDefiningCall { path, arg, kind: NameKind::Object | Sound }`, built with
  `NameDefiningCall::new("create.class.*", 0, NameKind::Object)`; a `*` segment matches any
  name; only a string literal argument defines a name), `host_names` (object names the host knows
  by itself), `sound_names`, `sound_module` (the module whose members are the sounds; a bare
  sound name compiles to `GetPrelude(module)` + `GetField(name)`; without it sounds use
  `GetHostName` like objects) and `module_callbacks` (§8.2).
- **Project index** (§13.6): `SourceLoader::list`, `Vm::project_index() -> Rc<ProjectIndex>`,
  `Vm::refresh_project_index()`, `CompileEnv::with_project` for compiles outside a VM. Each
  file is kept once in the source map (a compiled file with the same text reuses the index's
  source id).
- **AST**: `ClassMember::Field` has a `form` (`FieldForm::Var`, `Assign` or `SelfAssign`); the
  compiler decides with the members of the parents whether an `Assign`/`SelfAssign` line sets a
  property or declares a field (§9.5). Property lines are compiled into the class's field
  initializer in body order. No new instructions: members are `GetField`/`SetField`/`Invoke` on
  `self`, object names `GetHostName`, a class with the default base gets its parent with
  `GetPrelude`.

### 24.10 Implemented in M4.6 (fibers)

All in `murka_lang` (`vm/fibers.rs`), re-exported at the crate root:

```rust
pub struct FiberId { /* slot index + generation: stale ids are detected */ }
pub struct FiberOwner(pub u64);                 // opaque host tag
pub struct WaitRequest { pub seconds: f64 }     // 0 = next frame; never negative or NaN
pub enum FiberResult { Finished(Value), Suspended(WaitRequest), Failed(ScriptError), Cancelled }

impl<H> Vm<H> {
    // Spawning runs nothing; the callee and arguments are kept by the fiber. Natives may spawn.
    pub fn spawn_call(&mut self, f: Value, args: &[Value], owner: FiberOwner) -> FiberId;
    pub fn spawn_method(&mut self, obj: Value, name: &str, args: &[Value], owner: FiberOwner)
        -> FiberId;
    pub fn spawn_handler(&mut self, handler: &EventHandler, receiver: Option<Value>,
        event: Value, owner: FiberOwner) -> Result<FiberId, ScriptError>;
    pub fn spawn_module(&mut self, path: &str, owner: FiberOwner)
        -> Result<(Value, FiberId), MurkaError>;              // compiles like load_module
    pub fn spawn_source(&mut self, name: &str, text: &str, owner: FiberOwner)
        -> Result<(Value, FiberId), MurkaError>;              // like run_source
    pub fn resume(&mut self, host: &mut H, id: FiberId) -> FiberResult;   // host only
    pub fn resume_nested(&mut self, host: &mut H, id: FiberId) -> FiberResult; // natives (M5)
    pub fn cancel_fiber(&mut self, id: FiberId) -> bool;
    pub fn cancel_fibers_of(&mut self, owner: FiberOwner) -> usize;
    pub fn fiber_exists(&self, id: FiberId) -> bool;
    pub fn fiber_owner(&self, id: FiberId) -> Option<FiberOwner>;
    pub fn fiber_count(&self) -> usize;
    pub fn current_fiber(&self) -> Option<FiberId>;
    // For suspending natives: `return vm.suspend(WaitRequest { seconds })`.
    pub fn suspend(&self, request: WaitRequest) -> Result<Value, RuntimeError>;
    // Marks an entry where `wait` is an error with `message`.
    pub fn without_wait<R>(&mut self, message: &str, f: impl FnOnce(&mut Self) -> R) -> R;
}
```

- A suspending native returns the value of `Vm::suspend`: either an internal request (the VM
  replaces the call's result with `nil` and leaves the dispatch loop with `Raise::Suspend`) or the
  error of the table in §21.4. Only natives called by a call instruction (functions, built-in and
  engine methods) can suspend; an engine hook (getter, setter, operator, host name hook) that
  returns the request gets `cannot wait here: only a function call can wait`.
- `resume` from inside a script (a native) fails with `a fiber can only be resumed by the host,
  not while a script runs`; resuming an id that finished or was cancelled fails with `this
  fiber does not exist any more (it finished or was cancelled)`. Both are `Failed` results, not
  panics.
- **Added in M5:** `resume_nested` is for natives that start code which may wait (the engine's
  `create.class` runs `ready()` this way). The fiber runs on top of the calling code, in its
  own outermost dispatch loop, until it finishes, fails or suspends; the interrupted code (a
  fiber, or the root fiber of a host call) is parked meanwhile in its own slot (the root fiber
  in `Vm::parked_root`), so its open upvalues stay reachable and it is a GC root. The caller's
  script timeout goes on, finalizers run after the outer call, and nesting counts against
  `max_native_depth`. Resuming a fiber that is running (the caller itself) fails with `this
  fiber is running already`. Outside a native it behaves like `resume`.
- No new instructions, `Instr` is unchanged. Costs: one compare in `GetUpvalue`/`SetUpvalue`
  (is the upvalue's fiber the running one), one branch on a native's error path, and a few field
  saves per host call.

### 24.11 Implemented in M5 (engine bindings)

- **Host accessors** (`vm/host_api.rs`, generic, no engine names): `Vm::class_of(value)`,
  `Vm::class_name(class)`, `Vm::class_parent(class)`, `Vm::class_native_base(class)`,
  `Vm::store_field(instance, name, value)` (a script field, lock checked),
  `Vm::map_entries(map)`, `Vm::make_map(entries)`, `Vm::loaded_modules()` (for module
  handler tables) and `Vm::compile_module(path)` (compile a module and its imports without
  running anything; used by `murka check` and before a game starts).
- **L15 range diagnostics**: `HostInfo::property_ranges` maps a key to `ValueRange`s. The
  compiler checks number literals (also `-5` and the items of a value list) stored into
  `obj.p` (key `p`), `obj.part.p` (key `part.p`, e.g. `color.r`, `texture.rounding`),
  `module.p` for an engine module (`game.timeScale`), a property set with optional `self`
  and a class-body property line. One range applies to every list item, several apply by
  position (`color = 300, 0, 0` → "300 is out of range for 'color' (0 to 255)"). The targets
  of a smooth change (`A.alpha.smooth = 200, 1`, not the seconds) are checked the same way.
  `HostInfo::call_ranges` does the same for the arguments of built-in functions by name
  (`RGB`, `RGBA`), when the bare name means the built-in. Values computed at run time are
  clamped by the engine instead (engine-api.md §4.3).
- **More host information** (M5 part B fixes): `HostInfo::call_errors` (dotted call paths
  under an engine module that are compile errors, with the message: `create.Square` when the
  project has a class `Square`) and `HostInfo::object_names_complete` (the project index sees
  every scene and script, so a handler `func pressed("A")` for a name nothing defines gets a
  warning). An engine class (`Text`, `GameObject`, `Camera`) that is also a known object name
  means the object, like a project class (engine-api.md §2.3).
- **Module aliases** (M15.1 part C): `HostInfo::module_aliases` lists other spellings of engine
  modules (`("Camera", "camera")`). `parse_with_aliases` reads such a bare name in an
  *expression* as the module, before name resolution, so every member, call and `.smooth`
  works unchanged; types (`is`, `extends`, `: T`) are not expressions and keep the class. A
  file that declares the alias name itself (`class`, `var`, `global`, `func`) is left alone.
- **Native hooks** (M5 part B fixes): `NativeHooks::to_string` gives the text of an engine object
  for `print`, `str` and f-strings (`<GameObject "A">`, `RGB(255, 0, 0)`); a script
  `toString()` wins, and values inside lists and maps keep `<GameObject>`.
  `NativeHooks::nil_hint` explains why a property read as `nil` when the very next instruction
  fails on that `nil` (`A.texture.scale = 2` → "object 'A' has no texture: ..."): `GetField`
  notes the engine object, the property and the frame position; `GetField`/`SetField` with a
  `nil` receiver right after it ask the hook for the message.
- **Hint:** an undefined name that is a member of `math` (`round`, `sqrt`, `pi`, ...) says
  "(did you mean math.round?)".

### 24.12 Implemented in M16 (language)

- **`ParseOptions`** (`parser.rs`) replaces the `aliases` argument of `parse_with_aliases`:
  `{ aliases, events, docs }`, built with `ParseOptions::of_host(&HostInfo)` and passed to
  `parse_with_options`. `parse(...)` uses the empty default (`murka script`: no events, no
  aliases).
- **`CallStyle { Parens, Implicit, Command }`** replaces the `implicit: bool` of `ExprKind::Call`
  (§6.2); **`HandlerDecl::with_func`** (§8.1); **`StmtKind::Every(EveryDecl { interval, unit,
  body })`**, `ClassMember::Every` and `TimeUnit { Ms, S, M, H }` (§7.7).
- **`HostInfo::property_words`**: `"body.shape"` → `auto`, `box`, `circle`, `texture`,
  `collision` (filled by `murka-core` from `classdb::BODY_SHAPES`). The compiler emits a string
  constant for such a word after `body.shape =` and in comparisons with `body.shape`; a variable
  of yours with that name wins with a warning (`here 'box' is your variable 'box', not the shape;
  for the shape write "box" in quotes`).
- **Timer hook**: `Vm::set_timer_hook(Option<NativeFn<H>>)`, called by the hidden prelude native
  `<every>` (§7.7, §21.4).
- **Names**: `lexer::is_ident_start`, `is_ident_continue`, `is_identifier` (public),
  `lookalike::skeleton` (§2.2); `murka_core::format::syntax::is_ascii_plain_name` for writers of
  data files.
- No new instructions; `Instr` is unchanged. A visual script builds the same AST nodes.

## 25. Limits and safety

- No `unsafe` in `murka-lang` except where a benchmark proves the need; each `unsafe` block gets a
  safety comment and a test.
- Limits (configurable): call depth 1000, string length 2^31−1 bytes, list length u32::MAX, source
  file 16 MB, script timeout (section 21.6).
- Nesting of expressions, blocks and f-string expressions is limited to 128 levels (error:
  `expression or block is nested too deeply (limit 128)`), so that the recursive-descent parser
  and the compiler fit in a 1 MiB thread stack (about 3 KB of stack per level measured). Long
  flat chains such as `1 + 1 + ... + 1` are not limited by this: they are compiled in a loop.
  Other left-leaning chains (`and`, `or`, `a.b.c...`, `f()()...`) count one level per link when
  compiled.
- Native re-entry (a native function calling back into the VM, for example `list.sort(key)`
  inside a key function) costs about 1.2–1.7 KB of Rust stack per nested call, so it has its own
  limit: **200** nested `Vm::call`s (`VmConfig::max_native_depth`, configurable). Going deeper is
  a normal "stack overflow" runtime error; 200 levels fit in a 1 MiB thread stack with about a 3×
  margin (about 600 levels were measured).
- Integer arithmetic uses checked operations; overflow is a runtime error.
- All behavior is identical on 32-bit and 64-bit targets: `int` is always `i64`, indices are
  converted with checks, no `usize`-dependent semantics.

## 26. Determinism

Map iteration order is insertion order; `random` is seedable; no hash-order-dependent behavior is
visible to scripts. This keeps tests reproducible and allows replays later.

## 27. Bytecode files (`.mbc`) — later

v1 ships **source** scripts in exported games (decided) and compiles them at load time (compilation of a
typical game takes milliseconds). A serialized bytecode format (`.mbc`) comes later, for faster
startup and for users who do not want to ship source:

- Header: magic `MRKB`, format version `u16`, compiler build hash, flags.
- Sections: symbol table, constants, function protos (explicit little-endian encoding of each
  `Instr`), class protos, line tables (optional, strippable), source hash.
- A loader that sees a different format version refuses the file; the engine then recompiles from
  source if the source is present.

## 28. Implementation order (for the coder)

1. Lexer with full token set and positions; tests for every token kind and error.
2. Parser to AST with error recovery; AST pretty-printer for golden tests.
3. Resolver (scopes, local-by-default rules, upvalues, `var`/`const`, undefined names).
4. Compiler + VM for expressions, variables, `if`/`while`, functions, `print`.
5. Heap + GC (with a "GC on every allocation" stress mode for tests).
6. Closures, lists, maps, strings, f-strings, `for`, ranges.
7. Classes, inheritance, `super`, type locks.
8. Errors (`try`/`catch`/`finally`/`throw`), traces, call depth limit, timeout.
9. Modules and imports (both extensions, cycles).
10. Native interface (modules, classes, handles) with a test host.

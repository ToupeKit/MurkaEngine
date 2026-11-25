# MurkaPL Language Specification — Draft v0.1

Status: **draft**, owned by the architect. Part I is the language and Part II is the bytecode VM.
Code lives in `engine/crates/murka-lang` (see `docs/ARCHITECTURE.md`).

> **Engine API: `docs/engine-api.md`** (based on the user's examples and decisions E1–E11). Concrete engine names in this document (`self.x`, `input.touching()`,
> `load(...)`, `Sprite`, ...) are **illustrative**; `engine-api.md` wins where they differ. Only the
> *mechanism* for exposing engine functions and objects to the VM (section 24) is a design decision
> here. The engine API needs some **language changes** (optional `self`, `global`, event handler
> declarations, `wait`, camelCase core names, calls without `()`, ...); they are listed in section
> 16.1. The user approved them, but they are **not implemented yet**: until each lands (M4.5/M4.6),
> the sections below describe the implemented language (through M4). No part of the language or VM
> depends on specific API names.

User decisions reflected in this spec (see `docs/ARCHITECTURE.md` §20.2): 0-based indexing,
`import` binds a module object (plus `from ... import`), objects are created with `Player()`,
Lua-style truthiness, `#` comments, required `then`/`do`, ASCII-only identifiers in v0.1 (Unicode
planned), uncaught errors stop editor runs but are logged and skipped in exported games, script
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

`[A-Za-z_][A-Za-z0-9_]*`. Case-sensitive. **ASCII only in v0.1** (decided). Unicode is allowed in
strings and comments. Names starting with `_` are private to their module or class by convention
(section 13.3).

Unicode identifiers (for example Cyrillic: `var скорость = 5`) are **planned**. To keep that a small,
non-breaking change, the lexer is built like this from the start:

- It decodes the source as UTF-8 and works on `char`s, never on raw bytes; columns in diagnostics
  count characters.
- All identifier decisions go through two functions, `is_ident_start(char)` and
  `is_ident_continue(char)`. Enabling Unicode later means switching them to the Unicode
  `XID_Start`/`XID_Continue` properties (for example with the `unicode-ident` crate,
  `(MIT OR Apache-2.0) AND Unicode-3.0`) and NFC-normalizing identifiers.
- Symbols (interned names) are UTF-8 strings everywhere (VM, class registry, `.mscn` property and
  field names, JSON to the editor), so nothing downstream assumes ASCII.
- In v0.1 a non-ASCII letter where an identifier is expected gives a specific error:
  `non-ASCII identifiers are not supported yet`, not a generic "unexpected character".

### 2.3 Keywords

```
and       as        break     catch     class     const     continue  do
elif      else      end       extends   false     finally   for       from
func      if        import    in        is        nil       not       or
return    self      super     then      throw     true      try       var
while
```

Reserved for future use (they are errors as identifiers now): `await`, `enum`, `export`,
`global`, `match`, `signal`, `static`, `yield`.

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

MurkaPL variables are **local by default**. There are three levels of scope: function (including
nested blocks), module, and the built-in prelude. Globals shared between modules are not part of
v0.1 (section 16).

### 4.1 Declaration by assignment

A plain assignment `name = value` resolves `name` in this order:

1. A local or parameter of the current function that is already declared (textually earlier).
2. A local of an enclosing function (a closure variable / upvalue).
3. A module-level variable of the current module (declared anywhere at the top level of the file).
4. Otherwise it **declares a new local** of the current function.

```
score = 0                 # module-level variable

func add_points(n)
    score += n            # rule 3: updates the module variable
    bonus = n * 2         # rule 4: new local of add_points
end

func make_counter()
    count = 0             # new local of make_counter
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
- There is no conditional (ternary) expression in v0.1. `cond and a or b` works when `a` is truthy.

### 6.2 Calls

`f(a, b)`. Arguments are positional. Missing trailing arguments take their default value (if the
parameter has one) or are an error. Extra arguments are an error. Named arguments are reserved for
later.

## 7. Statements

### 7.1 Assignment

```
x = 1
self.hp -= 10
items[0] = "sword"
a, b = b, a              # parallel assignment: all right-hand values are evaluated first
```

In a parallel assignment the stores happen left to right after all right-hand values are
evaluated, so with a repeated target the rightmost value wins (`a, a = 1, 2` leaves `a == 2`).

Assignment targets: a name, a field (`obj.name`), an index (`obj[key]`). Compound operators
`+= -= *= /= //= %= **=` evaluate the target once. Assignment is a statement, not an expression.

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
    play_round()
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

## 9. Classes

```
import "enemy"

class Player extends Sprite            # Sprite: an engine class (illustrative)
    var speed: float = 200             # locked field
    hp = 100                           # dynamic field with a default
    name_tag = ""                      # every field must be declared in the class body
    const MAX_HP = 100                 # class constant

    func init(name)                    # constructor, optional
        self.name_tag = name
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
  gives each instance its own list.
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
- `str(obj)` calls `obj.to_string()` if defined, otherwise gives `<Player>`.
- Resolved in M3: in one file, a parent class must be declared before its child. The compiler
  reports a duplicate member name in one class body and a field that a parent of the same file
  already declares; every other clash (for example a method named like a parent's field, or a
  field of a parent from elsewhere such as `Error`) is an error when the class is created.
  Methods and constants may override the parent's. `print`, `str()` and f-strings call
  `to_string()` (it must return a string); instances inside lists and maps are shown as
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

Operator overloading for user classes is reserved for later. Engine-provided value types may define
operators natively (section 24.4).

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
engine API): `push(v)`, `pop()`, `insert(i, v)`, `remove_at(i)`, `remove(v)`, `clear()`,
`contains(v)`, `index_of(v)`, `slice(a, b)`, `sort()`, `sort(key_func)`, `reverse()`, `copy()`,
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
- Core methods: `sub`, `find`, `split`, `replace`, `trim`, `upper`, `lower`, `starts_with`,
  `ends_with`, `format`-like helpers. Finalized with the standard library.

### 11.3 f-strings

```
label = f"HP: {self.hp}/{Player.MAX_HP}"
literal_braces = f"{{not interpolated}}"
```

Each `{expr}` is evaluated and converted with `str()`. Format specifiers (`{x:.2}`) are reserved.

## 12. Errors

### 12.1 Raising and catching

```
try
    data = load_level(name)
catch err
    print(f"could not load {name}: {err.message}")
    data = default_level()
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
  wrapped with its plain text form (`<Player>`, without calling `to_string()`). An uncaught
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

## 14. Built-in prelude (language core)

Always available, can be shadowed by module or local names:

`print(...)`, `input(prompt = "")`, `len(x)`, `str(x)`, `int(x)`, `float(x)`, `type(x)`,
`range(...)`, `assert(cond, msg)`, `Error`, and the core library modules `math` (with `pi`,
`sqrt`, `sin`, `floor`, `clamp`, `lerp`, ...), `string` helpers, and `random` (seedable).

`math.min`/`math.max` return the first of equal arguments and NaN if any argument is NaN; `math.clamp` returns NaN for a NaN value and raises `clamp bounds must not be nan` for a NaN bound. `len(range(...))` raises `range is too long` if the count does not fit in an int (iteration still works).

`input(prompt)` is console input: it prints the prompt (no newline), reads one line from the
host's input source and returns it without the line ending, or `nil` at the end of the input or
when the host has no input source. It works in `murka script` (standard input) and later in the
editor console; games use on-screen input instead.

Engine modules and engine classes are added to the prelude by the engine (section 24). Their names
are not part of the language spec.

## 15. Grammar (EBNF sketch)

```
module       = { statement } ;
statement    = var_decl | const_decl | func_decl | class_decl | import_stmt
             | if_stmt | while_stmt | for_stmt | try_stmt
             | "return" [ expr ] | "break" | "continue" | "throw" expr
             | assignment | expr ;                       (* expr: calls only, checked later *)
block        = { statement } ;
var_decl     = "var" NAME [ ":" type ] [ "=" expr ] ;
const_decl   = "const" NAME [ ":" type ] "=" expr ;
func_decl    = "func" NAME "(" [ params ] ")" block "end" ;
params       = param { "," param } [ "," ] ;
param        = NAME [ ":" type ] [ "=" expr ] ;
class_decl   = "class" NAME [ "extends" qualname ] { member } "end" ;   (* top level only *)
member       = var_decl | const_decl | func_decl | NAME "=" expr ;
import_stmt  = "import" STRING [ "as" NAME ]
             | "from" STRING "import" NAME [ "as" NAME ] { "," NAME [ "as" NAME ] } ;
if_stmt      = "if" expr "then" block { "elif" expr "then" block } [ "else" block ] "end" ;
while_stmt   = "while" expr "do" block "end" ;
for_stmt     = "for" NAME [ "," NAME ] "in" expr "do" block "end" ;
try_stmt     = "try" block [ "catch" [ NAME ] block ] [ "finally" block ] "end" ;
assignment   = target { "," target } ( "=" | augop ) expr { "," expr } ;
target       = NAME | postfix "." NAME | postfix "[" expr "]" ;
type         = qualname ;
qualname     = NAME { "." NAME } ;
expr         = (* precedence climbing, table in 6.1 *) ;
postfix      = primary { "(" [ args ] ")" | "[" expr "]" | "." NAME } ;
primary      = literal | NAME | "self" | "super" "." NAME | "(" expr ")"
             | list_lit | map_lit | fstring | "func" "(" [ params ] ")" block "end" ;
map_lit      = "{" [ map_entry { "," map_entry } [ "," ] ] "}" ;
map_entry    = ( NAME | STRING | INT | FLOAT | "true" | "false" | "[" expr "]" ) ":" expr ;
```

Rules not captured by the grammar: augmented assignment allows one target; parallel assignment
needs equal counts; an expression statement must be a call.

## 16. Not in v0.1 (reserved or later)

Globals shared across modules (`global` reserved), coroutines/`await`/`yield` (the VM design keeps
this possible, section 21.4), `match`, `enum`, signals/events in the language, static methods,
operator overloading for user classes, typed containers, return types, named and variadic
arguments, iterator protocol for user classes, Unicode identifiers, format specifiers.

### 16.1 Approved changes for the engine API (to implement)

`docs/engine-api.md` §20 needs these changes; the user approved them (2026-11, decisions E1–E11 in
`engine-api.md` §22). The sections above describe the language as implemented (through M3) and stay
valid until a change is implemented; each change then updates its section.

| Id | Change | Affects | Milestone |
|----|--------|---------|-----------|
| L1 | Project index pre-pass (all classes, globals and known object names of a project, parse only) | §4, §13 | M4.5 |
| L2 | Known host names: unresolved bare names that are known object/sound names compile to a run-time host lookup; a name that is both a class and an object means the object except after `extends`, `is`, `:`, `create.class.` and in direct calls; a name that is both an object and a sound means the object, with a warning suggesting `audio.Name` | §4.1 | M4.5 |
| L3 | Optional `self` in methods (members before module names; built-in names never hidden; assigning to a built-in name in a method is an error). **Behavior change**: a bare field name in a method is the field, not a new local | §4.1, §9 | M4.5 |
| L4 | Host-provided default base class for classes without `extends` | §9.3 | M4.5 |
| L5 | Class-body property lines (`self.p = v`, `p = v` for inherited/engine members) as per-instance defaults | §9.1, §15 | M4.5 |
| L6 | One assignment target with several values packs them into a list (was a compile error) | §7.1 | M4.5 |
| L7 | `obj.p.smooth = values..., seconds` lowered to an AST `Tween` statement (host built-in call) | §7.1, §15 | M4.5 |
| L8 | Event handler declarations `func name("A", ...)` / `func name.class(...)` with a hidden `event` parameter; handler tables in module and class protos | §8, §15, §21.3 | M4.5 |
| L9 | Keywords allowed as member names after `.` (`create.class`, `find.class`) | §6, §15 | M4.5 |
| L10 | `global` declarations and `global.x` access; VM-wide globals table | §4, §16 | M4.5 |
| L11 | `static` no longer reserved | §2.3 | M4.5 |
| L12 | **Statement-level calls without `()`**: an expression statement that is only a member access (`Music.pause`, `super.ready`) is a call with no arguments; a statement that is only a bare name is a call when the name is a function or method (`jump` in a class ≡ `self.jump()`, `wait` ≡ `wait()`); elsewhere the expression is the method value as today. A non-callable value as such a statement is an error ("this line does nothing"); a class name alone is a compile error. Parsed as a `Call` with no arguments. Hint for `wait 2 then` | §6.2, §7, §15 | M4.5 |
| L13 | **camelCase everywhere**. Renames (all core names with an underscore): `physics_update` → `physicsUpdate`, `to_string` → `toString`, `remove_at` → `removeAt`, `index_of` → `indexOf`, `starts_with` → `startsWith`, `ends_with` → `endsWith`; no aliases (the old names get a "did you mean" hint). **Behavior change** | §9.3, §10.1, §11.2, §14, §21.3 | M4.5 |
| L14 | Fibers: one per host entry, suspending natives (`wait(seconds)`), host scheduling API | §21.1, §21.4, §21.6 | M4.6 |
| L15 | Compile-time range checks for literal values stored into engine properties | §5.2 | M5 |
| L16 | A `func` named like both a host callback and a built-in (`draw`, `input`) is a callback registration and never hides the built-in | §4.1, §14 | M4.5 |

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
- v0.1 has one fiber per VM. The `Fiber` struct exists from the start so coroutines can be added
  later (section 21.4).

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
  Bits follow `vm::CALLBACK_NAMES` (`ready`, `update`, `physics_update`, `draw`, `input`).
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

### 21.4 Future: coroutines

Coroutines (for `wait(1.0)`-style game logic) would be one `Fiber` per coroutine, resumed by the
engine each frame. As in Lua, a fiber cannot yield across a native call frame; the design keeps
native re-entry explicit so this rule can be enforced.

Proposed (`docs/engine-api.md` §9, milestone M4.6): the engine runs every entry (scene-script top
level, `ready`, each event handler call) on its own fiber; `wait(seconds)` is a native that
suspends the current fiber; `update`/`physicsUpdate`/`draw`/`input`, module imports and nested
native calls cannot suspend (error). The script timeout (21.6) applies per resume.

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

Decided values: **5 s** per top-level call (one engine callback, or one module's top-level code) in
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
script` uses 5 s unless `--no-timeout` is given.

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
brief (`ready`, `update(dt)`, `physics_update(dt)`, `draw()`, `input(event)`), guarded by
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

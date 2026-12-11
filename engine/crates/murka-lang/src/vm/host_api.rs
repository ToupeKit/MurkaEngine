//! Small accessors a host needs to work with script values (M5, `docs/murkapl.md` §24.11):
//! classes and their chain, instance fields, maps, the loaded modules, and compiling a module
//! without running it. Nothing here knows engine names.

use murka_i18n::t;

use super::{RuntimeError, Vm};
use crate::diagnostic::MurkaError;
use crate::heap::{NativeClassId, Object};
use crate::map::MapObj;
use crate::value::Value;

impl<H> Vm<H> {
    /// The class of an instance, or `None` for other values.
    pub fn class_of(&self, value: Value) -> Option<Value> {
        let inst = self.heap.instance(value.as_obj()?)?;
        Some(Value::Obj(inst.class))
    }

    /// The name of a class value.
    pub fn class_name(&self, class: Value) -> Option<&str> {
        self.heap.class(class.as_obj()?).map(|c| c.name.as_str())
    }

    /// The parent of a class value (`None` without one).
    pub fn class_parent(&self, class: Value) -> Option<Value> {
        let c = self.heap.class(class.as_obj()?)?;
        c.superclass.map(Value::Obj)
    }

    /// The engine base class of a class value: the class itself for an engine class,
    /// inherited for a script class; `None` for plain script classes.
    pub fn class_native_base(&self, class: Value) -> Option<NativeClassId> {
        self.heap.class(class.as_obj()?)?.native_base
    }

    /// The parameter names of method `name` of a class value (inherited methods too), or
    /// `None` when the class has no such script method. An engine callback compiled with
    /// the hidden `event` parameter (`func pressed()` in a class) gives `["event"]`, so a
    /// host can tell `func collision()` from `func collision(other)`.
    pub fn method_params(&self, class: Value, name: &str) -> Option<Vec<String>> {
        let c = self.heap.class(class.as_obj()?)?;
        let member = c.methods.iter().find_map(|(key, member)| {
            let text = self.heap.as_string(Value::Obj(*key))?;
            (text.as_str() == name).then_some(member)
        })?;
        match self.heap.get(member.value.as_obj()?) {
            Object::Closure(closure) => {
                let arity = usize::from(closure.proto.arity);
                // Slot 0 is `self`; the parameters follow.
                Some(
                    closure
                        .proto
                        .local_names
                        .iter()
                        .skip(1)
                        .take(arity)
                        .cloned()
                        .collect(),
                )
            }
            _ => None,
        }
    }

    /// Stores `value` in the field `name` of a script instance, checking the field's lock
    /// (an int becomes a float for a `float` lock). Engine properties are not reached.
    pub fn store_field(
        &mut self,
        instance: Value,
        name: &str,
        value: Value,
    ) -> Result<(), RuntimeError> {
        let Some(r) = instance.as_obj() else {
            return Err(RuntimeError::new(t!(
                LangFieldCannotSet,
                name = name,
                ty = self.type_name(instance)
            )));
        };
        let Some(class) = self.heap.instance(r).map(|i| i.class) else {
            return Err(RuntimeError::new(t!(
                LangFieldCannotSet,
                name = name,
                ty = self.type_name(instance)
            )));
        };
        let sym = self.intern(name);
        self.set_instance_field(r, class, sym, name, value)
            .map_err(RuntimeError::new)
    }

    /// The entries of a map value in insertion order, or `None` for other values.
    pub fn map_entries(&self, map: Value) -> Option<Vec<(Value, Value)>> {
        self.heap.map(map.as_obj()?).map(|m| m.iter().collect())
    }

    /// A new map with these entries (a later entry replaces an earlier one with the same
    /// key). Errors describe an invalid key (`nil`, NaN).
    pub fn make_map(&mut self, entries: &[(Value, Value)]) -> Result<Value, RuntimeError> {
        let mut map = MapObj::new();
        for &(k, v) in entries {
            let (key, key_value) = self.heap.insert_key(k).map_err(RuntimeError::new)?;
            map.insert(key, key_value, v).map_err(RuntimeError::new)?;
        }
        Ok(Value::Obj(self.heap.alloc(Object::Map(map))))
    }

    /// The modules registered in the VM (loaded, or still running their top-level code on
    /// a fiber), by path, sorted by path.
    pub fn loaded_modules(&self) -> Vec<(String, Value)> {
        let mut out: Vec<(String, Value)> = self
            .modules
            .iter()
            .map(|(path, &m)| (path.clone(), Value::Obj(m)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Compiles the module at `path` and every module it imports without running any code
    /// (for checking a project). Returns the module's canonical path. Compiled modules are
    /// cached like those of [`Vm::load_module`].
    pub fn compile_module(&mut self, path: &str) -> Result<String, MurkaError> {
        let path = self.entry_path(path)?;
        self.compile_graph(&path, None, None)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use crate::{MemoryLoader, MurkaError, Value, Vm, VmConfig};

    #[test]
    fn classes_fields_and_maps() {
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        let module = vm
            .run_source(
                &mut (),
                "m.murka",
                "class A\n    var n: float = 1\nend\nclass B extends A\nend\nb = B()\n",
            )
            .unwrap();
        let b = vm.module_var(module, "b").unwrap();
        let class = vm.class_of(b).unwrap();
        assert_eq!(vm.class_name(class), Some("B"));
        let parent = vm.class_parent(class).unwrap();
        assert_eq!(vm.class_name(parent), Some("A"));
        assert!(vm.class_parent(parent).is_none());
        assert!(vm.class_native_base(class).is_none());
        vm.store_field(b, "n", Value::Int(3)).unwrap();
        assert!(matches!(vm.instance_field(b, "n"), Some(Value::Float(f)) if f == 3.0));
        let s = vm.intern("x");
        let e = vm.store_field(b, "n", s).unwrap_err();
        assert!(e.message.contains("float"), "{}", e.message);
        assert!(vm.store_field(b, "nope", Value::Nil).is_err());
        assert!(vm.store_field(Value::Int(1), "n", Value::Nil).is_err());

        let k = vm.intern("k");
        let map = vm
            .make_map(&[(k, Value::Int(1)), (Value::Int(2), Value::Bool(true))])
            .unwrap();
        let entries = vm.map_entries(map).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(vm.display(map), "{\"k\": 1, 2: true}");
        assert!(vm.make_map(&[(Value::Nil, Value::Nil)]).is_err());
        assert!(vm.map_entries(Value::Nil).is_none());
        assert!(
            vm.loaded_modules()
                .iter()
                .any(|(p, m)| p == "m.murka" && vm.values_equal(*m, module))
        );
    }

    #[test]
    fn range_diagnostics() {
        use crate::ValueRange;
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        let percent = ValueRange {
            min: Some(0.0),
            max: Some(100.0),
        };
        let info = vm.host_info_mut();
        info.property_ranges.insert("alpha".into(), vec![percent]);
        info.property_ranges.insert(
            "color".into(),
            vec![
                ValueRange {
                    min: Some(0.0),
                    max: Some(255.0),
                },
                ValueRange {
                    min: Some(0.0),
                    max: None,
                },
            ],
        );
        let source = "class A\n    var alpha = 0\nend\na = A()\na.alpha = 150\na.alpha = -0.5\n\
                      a.alpha = 100\na.color = 300, -1\nv = 999\na.alpha = v\n";
        match vm.run_source(&mut (), "m.murka", source) {
            Err(MurkaError::Compile(d)) => {
                let messages: Vec<&str> = d.iter().map(|d| d.message.as_str()).collect();
                assert_eq!(
                    messages,
                    [
                        "150 is out of range for 'alpha' (0 to 100)",
                        "-0.5 is out of range for 'alpha' (0 to 100)",
                        "300 is out of range for 'color' (0 to 255)",
                        "-1 is out of range for 'color' (0 or more)",
                    ]
                );
                assert_eq!((d[0].loc.line, d[0].loc.col), (5, 11));
            }
            other => panic!("expected range errors, got {other:?}"),
        }
    }

    #[test]
    fn compile_without_running() {
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        let mut loader = MemoryLoader::new();
        loader.insert("main.murka", "import \"lib\"\nprint(\"ran\")\n");
        loader.insert("lib.murka", "x = 1 +\n");
        vm.set_loader(Box::new(loader));
        match vm.compile_module("main") {
            Err(MurkaError::Compile(d)) => assert!(!d.is_empty()),
            other => panic!("expected compile errors, got {other:?}"),
        }
        let mut loader = MemoryLoader::new();
        loader.insert("ok.murka", "print(\"ran\")\n");
        vm.set_loader(Box::new(loader));
        assert_eq!(vm.compile_module("ok").unwrap(), "ok.murka");
        assert!(vm.loaded_modules().is_empty());
    }
}

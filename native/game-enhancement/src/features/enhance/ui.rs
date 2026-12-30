//! Port of BattleUINative 1.8.8. scr.py owns the five settings. The companion
//! DLL's category_of_path, canvas_callback and apply_entry define the paths,
//! scan budget and save-on-first-hide semantics.
use super::*;
use crate::runtime::Collection;
use neo_game_enhancement::HiddenGroups;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::atomic::AtomicU8,
};

const ROOTS: [&str; 2] = ["[Script]BattleUIRoot", "[Transform]BattleManager"];
const RESCAN: Duration = Duration::from_secs(3);
const MAX_COMPONENTS: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Group {
    Hud = 1,
    Status = 2,
    Clash = 4,
    Damage = 8,
    Frame = 16,
}

fn mask(groups: HiddenGroups) -> u8 {
    [
        (groups.hud, Group::Hud),
        (groups.status, Group::Status),
        (groups.clash, Group::Clash),
        (groups.total_damage, Group::Damage),
        (groups.presentation_frame, Group::Frame),
    ]
    .into_iter()
    .filter(|(hide, _)| *hide)
    .fold(0, |bits, (_, group)| bits | group as u8)
}

fn category(path: &str) -> Option<Group> {
    let any = |names: &[&str]| names.iter().any(|name| path.contains(name));
    if any(&["DialogHolder", "DialogText", "Subtitle"]) {
        None
    } else if any(&["BattleEncounterDamageTypoController", "TotalDamage"]) {
        Some(Group::Damage)
    } else if any(&["SkillAndCoin", "SkillIcon", "SkillViewCanvas", "CoinUI"]) {
        Some(Group::Clash)
    } else if any(&["BattleRetterBoxUI", "BattleCutSceneUI", "OutterGradiant"]) {
        Some(Group::Frame)
    } else if path.contains("BattleUnitView(Clone)")
        && any(&[
            "[Canvas]BottomUI",
            "[Canvas]UpperUI",
            "[Canvas]UIByDirection",
        ])
    {
        Some(Group::Status)
    } else if path.contains(ROOTS[0]) {
        Some(Group::Hud)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct Property {
    get: Method,
    set: Method,
}

impl Property {
    fn read(self, rt: &dyn Runtime, target: Object) -> Result<Value> {
        invoke(rt, self.get, Receiver::Instance(target), &[])
    }

    fn write(self, rt: &dyn Runtime, target: Object, value: Value) -> Result<()> {
        invoke(
            rt,
            self.set,
            Receiver::Instance(target),
            std::slice::from_ref(&value),
        )?;
        if !self.read(rt, target)?.same(&value) {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

struct Visuals {
    alive: Method,
    alpha: Property,
    raycast: Property,
    off: Property,
}

// Each variant retains the exact original values, including already invisible
// and already non-interactive graphics. Never deactivate a parent GameObject.
enum Visual {
    Graphic {
        source: Object,
        saved: Option<(f32, bool)>,
    },
    Renderer {
        saved: Option<bool>,
    },
}

struct Entry {
    group: Group,
    visual: Visual,
    scanned: Option<Instant>,
}

impl Entry {
    fn dirty(&self) -> bool {
        match self.visual {
            Visual::Graphic { saved, .. } => saved.is_some(),
            Visual::Renderer { saved } => saved.is_some(),
        }
    }

    fn apply(
        &mut self,
        rt: &dyn Runtime,
        api: &Visuals,
        target: Object,
        hidden: u8,
    ) -> Result<bool> {
        let hide = hidden & self.group as u8 != 0;
        if !hide && !self.dirty() {
            return Ok(false);
        }
        match &mut self.visual {
            Visual::Graphic { source, saved } => {
                let Value::F32(alpha) = api.alpha.read(rt, target)? else {
                    return Err(Error::FieldType);
                };
                let raycast = flag(api.raycast.read(rt, *source)?)?;
                let original = *saved.get_or_insert((alpha, raycast));
                let (next, clickable) = if hide { (0., false) } else { original };
                // Disable hit testing before hiding, restore it after showing.
                if raycast && !clickable {
                    api.raycast.write(rt, *source, Value::Bool(false))?;
                }
                if alpha != next {
                    api.alpha.write(rt, target, Value::F32(next))?;
                }
                if !raycast && clickable {
                    api.raycast.write(rt, *source, Value::Bool(true))?;
                }
                if !hide {
                    *saved = None;
                }
                Ok(alpha != next || raycast != clickable)
            }
            Visual::Renderer { saved } => {
                let off = flag(api.off.read(rt, target)?)?;
                let original = *saved.get_or_insert(off);
                let next = hide || original;
                if off != next {
                    api.off.write(rt, target, Value::Bool(next))?;
                }
                if !hide {
                    *saved = None;
                }
                Ok(off != next)
            }
        }
    }
}

struct Nodes {
    find: Method,
    get_type: Method,
    children: Method,
    transform: Method,
    parent: Method,
    name: Method,
    renderer: Method,
    visuals: Visuals,
}

// The binding's Direct bridge passes managed reference arguments as native
// pointer slots. Only fixed signatures with reference/boolean arguments here.
fn direct(rt: &dyn Runtime, method: Method, on: Receiver, args: &[Value]) -> Result<Value> {
    rt.call(method, on, args, CallMode::Direct)
}

impl Nodes {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let unity = |name| rt.class("UnityEngine", name);
        let ty = rt.class("System", "Type")?;
        let go = unity("GameObject")?;
        let component = unity("Component")?;
        let transform = unity("Transform")?;
        let graphic = rt.class("UnityEngine.UI", "Graphic")?;
        let canvas = unity("CanvasRenderer")?;
        let renderer = unity("Renderer")?;
        let obj = unity("Object")?;
        let property = |class, get, set, t| -> Result<Property> {
            Ok(Property {
                get: rt.method(class, get, &[], t)?,
                set: rt.method(class, set, &[t], Type::Void)?,
            })
        };
        Ok(Self {
            find: rt.method(go, "Find", &[Type::String], Type::Object(go))?,
            get_type: rt.method(ty, "GetType", &[Type::String], Type::Object(ty))?,
            // Return type Component[] is assignable to System.Array. Use
            // the full signature to exclude the generic List<T> overload.
            children: rt.method(
                go,
                "GetComponentsInChildren",
                &[Type::Object(ty), Type::Bool],
                Type::Object(rt.class("System", "Array")?),
            )?,
            transform: rt.method(component, "get_transform", &[], Type::Object(transform))?,
            parent: rt.method(transform, "get_parent", &[], Type::Object(transform))?,
            name: rt.method(obj, "get_name", &[], Type::String)?,
            renderer: rt.method(graphic, "get_canvasRenderer", &[], Type::Object(canvas))?,
            visuals: Visuals {
                alive: rt.method(obj, "op_Implicit", &[Type::Object(obj)], Type::Bool)?,
                alpha: property(canvas, "GetAlpha", "SetAlpha", Type::F32)?,
                off: property(
                    renderer,
                    "get_forceRenderingOff",
                    "set_forceRenderingOff",
                    Type::Bool,
                )?,
                raycast: property(
                    graphic,
                    "get_raycastTarget",
                    "set_raycastTarget",
                    Type::Bool,
                )?,
            },
        })
    }

    fn alive(&self, rt: &dyn Runtime, obj: Object) -> Result<bool> {
        // Unity's destroyed-object check replaces the source's m_CachedPtr read.
        flag(direct(
            rt,
            self.visuals.alive,
            Receiver::Static,
            &[Value::Object(Some(obj))],
        )?)
    }

    fn path(&self, rt: &dyn Runtime, source: Object) -> Result<String> {
        let mut node = object(invoke(rt, self.transform, Receiver::Instance(source), &[])?)?;
        let mut path = String::new();
        for _ in 0..24 {
            let Some(current) = node else { break };
            let on = Receiver::Instance(current);
            let Value::String(Some(name)) = invoke(rt, self.name, on, &[])? else {
                return Err(Error::FieldType);
            };
            path.push('/');
            path.push_str(&name);
            if name.contains(ROOTS[0]) {
                break;
            }
            node = object(invoke(rt, self.parent, on, &[])?)?;
        }
        Ok(path)
    }
}

struct Batch {
    array: Collection,
    graphic: bool,
    index: usize,
    len: usize,
}

struct Cache {
    api: Nodes,
    types: Option<[Object; 2]>,
    entries: HashMap<Object, Entry>,
    pending: VecDeque<Batch>,
    seen: HashSet<Object>,
    last: Option<Instant>,
}

impl Cache {
    fn new(rt: &dyn Runtime) -> Result<Self> {
        Ok(Self {
            api: Nodes::bind(rt)?,
            types: None,
            entries: HashMap::new(),
            pending: VecDeque::new(),
            seen: HashSet::new(),
            last: None,
        })
    }

    fn scan(&mut self, rt: &dyn Runtime) -> Result<()> {
        let types = match self.types {
            Some(types) => types,
            None => {
                let resolve = |name: &str| -> Result<Object> {
                    object(direct(
                        rt,
                        self.api.get_type,
                        Receiver::Static,
                        &[Value::String(Some(name.into()))],
                    )?)?
                    .ok_or(Error::ClassNotFound)
                };
                let types = [
                    resolve("UnityEngine.UI.Graphic, UnityEngine.UI")?,
                    resolve("UnityEngine.Renderer, UnityEngine.CoreModule")?,
                ];
                self.types = Some(types);
                types
            }
        };
        self.seen.clear();
        self.last = Some(Instant::now());
        for root in ROOTS {
            let go = object(direct(
                rt,
                self.api.find,
                Receiver::Static,
                &[Value::String(Some(root.into()))],
            )?)?;
            let Some(go) = go else { continue };
            for (index, ty) in types.into_iter().enumerate() {
                let array = object(direct(
                    rt,
                    self.api.children,
                    Receiver::Instance(go),
                    &[Value::Object(Some(ty)), Value::Bool(true)],
                )?)?
                .ok_or(Error::InvokeFailed)?;
                let array = Collection::Array(array);
                let len = rt.len(array)?;
                if len > MAX_COMPONENTS {
                    return Err(Error::StateLimit);
                }
                self.pending.push_back(Batch {
                    array,
                    graphic: index == 0,
                    index: 0,
                    len,
                });
            }
        }
        Ok(())
    }

    fn collect(&mut self, rt: &dyn Runtime) -> Result<()> {
        let start = Instant::now();
        if self.pending.is_empty() && self.last.is_none_or(|t| t.elapsed() >= RESCAN) {
            self.scan(rt)?;
        }
        // Same 1024-item / ~4ms slice as the hidden-mode source callback.
        for _ in 0..1024 {
            if start.elapsed() >= Duration::from_millis(4) {
                break;
            }
            let Some(batch) = self.pending.front_mut() else {
                break;
            };
            if batch.index == batch.len {
                self.pending.pop_front();
                continue;
            }
            let index = batch.index;
            batch.index += 1;
            let Some(source) = object(rt.element(batch.array, index)?)? else {
                continue;
            };
            if !self.seen.insert(source) || !self.api.alive(rt, source)? {
                continue;
            }
            let Some(group) = category(&self.api.path(rt, source)?) else {
                continue;
            };
            let (target, visual) = if batch.graphic {
                let Some(renderer) = object(invoke(
                    rt,
                    self.api.renderer,
                    Receiver::Instance(source),
                    &[],
                )?)?
                else {
                    continue;
                };
                (
                    renderer,
                    Visual::Graphic {
                        source,
                        saved: None,
                    },
                )
            } else {
                (source, Visual::Renderer { saved: None })
            };
            let scanned = self.last;
            self.entries
                .entry(target)
                .and_modify(|item| {
                    item.group = group;
                    item.scanned = scanned;
                })
                .or_insert(Entry {
                    group,
                    visual,
                    scanned,
                });
        }
        Ok(())
    }

    fn apply(&mut self, rt: &dyn Runtime, hidden: u8) -> Result<bool> {
        let mut changed = false;
        let mut error = None;
        self.entries.retain(|&target, entry| {
            // Pooled nodes can move to a different tree, including subtitles.
            // Only retire an unseen entry after completing all four batches.
            let keep = !self.pending.is_empty() || entry.scanned == self.last;
            let mask = if keep { hidden } else { 0 };
            if mask & entry.group as u8 == 0 && !entry.dirty() {
                return keep;
            }
            let result = (|| {
                if !self.api.alive(rt, target)? {
                    return Ok(false);
                }
                if let Visual::Graphic { source, .. } = entry.visual {
                    if !self.api.alive(rt, source)? {
                        return Ok(false);
                    }
                }
                changed |= entry.apply(rt, &self.api.visuals, target, mask)?;
                Ok(keep)
            })();
            result.unwrap_or_else(|e| {
                error = Some(e);
                true
            })
        });
        error.map_or(Ok(changed), Err)
    }
}

impl Properties for Cache {
    fn dirty(&self) -> bool {
        self.entries.values().any(Entry::dirty)
    }
    fn restore(&mut self, rt: &dyn Runtime) -> Result<()> {
        self.apply(rt, 0).map(|_| ())
    }
}

pub(super) struct BattleUi {
    cache: Arc<GameThread<Cache>>,
    hidden: Arc<AtomicU8>,
}

impl Effect for BattleUi {
    const ID: DisplayId = DisplayId::E07;
    type Setting = u8;
    fn setting(options: &DisplayOptions) -> Option<u8> {
        let bits = mask(options.hidden);
        (bits != 0).then_some(bits)
    }
    fn update(&self, bits: u8) {
        self.hidden.store(bits, Ordering::Release);
    }
    fn release(&self) -> Result<()> {
        self.cache.release()
    }
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, bits: u8) -> Result<Self> {
        let rt = ctx.runtime.clone();
        let canvas = rt.class("UnityEngine", "Canvas")?;
        let render = rt.method(canvas, "SendWillRenderCanvases", &[], Type::Void)?;
        let cache = GameThread::new(Cache::new(rt.as_ref())?);
        let hidden = Arc::new(AtomicU8::new(bits));
        let state = cache.clone();
        let flags = hidden.clone();
        // SAFETY: static void render notification. Run after Unity's own
        // animation/layout work without changing its arguments or result.
        unsafe {
            hooks.add(ctx, rt.target(render)?, move |call| {
                if call.phase() != Phase::After {
                    return Ok(false);
                }
                let rt = rt.as_ref();
                state.tick(rt, |cache| {
                    let scan = cache.collect(rt);
                    let applied = cache.apply(rt, flags.load(Ordering::Acquire));
                    scan.and(applied)
                })
            })?
        }
        Ok(Self { cache, hidden })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Class;

    fn id(n: usize) -> NonZeroUsize {
        NonZeroUsize::new(n).unwrap()
    }

    struct FakeUi {
        alpha: Mutex<f32>,
        raycast: AtomicBool,
        off: AtomicBool,
        scans: AtomicU64,
    }

    impl Runtime for FakeUi {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn class(&self, _: &str, _: &str) -> Result<Class> {
            Ok(Class(id(1)))
        }
        fn method(&self, _: Class, name: &str, _: &[Type], _: Type) -> Result<Method> {
            Ok(Method(id(match name {
                "Find" => 1,
                "GetType" => 2,
                "GetComponentsInChildren" => 3,
                "op_Implicit" => 4,
                "get_transform" => 5,
                "get_name" => 6,
                "get_parent" => 7,
                "get_canvasRenderer" => 8,
                "GetAlpha" => 9,
                "SetAlpha" => 10,
                "get_raycastTarget" => 11,
                "set_raycastTarget" => 12,
                "get_forceRenderingOff" => 13,
                "set_forceRenderingOff" => 14,
                _ => return Err(Error::MethodNotFound),
            })))
        }
        fn len(&self, _: Collection) -> Result<usize> {
            Ok(1)
        }
        fn element(&self, array: Collection, index: usize) -> Result<Value> {
            assert_eq!(index, 0);
            let Collection::Array(o) = array else {
                panic!()
            };
            Ok(Value::Object(Some(o)))
        }
        fn call(&self, method: Method, on: Receiver, args: &[Value], _: CallMode) -> Result<Value> {
            let obj = |n| Value::Object(Some(Object(id(n))));
            match (method.0.get(), args) {
                (1, [Value::String(Some(name))]) => {
                    assert!(ROOTS.contains(&name.as_str()));
                    self.scans.fetch_add(1, Ordering::Relaxed);
                    Ok(obj(1))
                }
                (2, [Value::String(Some(name))]) => {
                    Ok(obj(if name.contains("Graphic") { 2 } else { 3 }))
                }
                (3, [ty, Value::Bool(true)]) => Ok(ty.clone()),
                (4, _) => Ok(Value::Bool(true)),
                (5, []) => Ok(match on {
                    Receiver::Instance(o) => Value::Object(Some(o)),
                    _ => unreachable!(),
                }),
                (6, []) => Ok(Value::String(Some(
                    if on == Receiver::Instance(Object(id(2))) {
                        ROOTS[0].into()
                    } else {
                        "SkillIcon".into()
                    },
                ))),
                (7, []) => Ok(Value::Object(None)),
                (8, []) => Ok(obj(4)),
                (9, []) => Ok(Value::F32(*self.alpha.lock().unwrap())),
                (10, [Value::F32(v)]) => {
                    *self.alpha.lock().unwrap() = *v;
                    Ok(Value::Void)
                }
                (11, []) => Ok(Value::Bool(self.raycast.load(Ordering::Relaxed))),
                (12, [Value::Bool(v)]) => {
                    self.raycast.store(*v, Ordering::Relaxed);
                    Ok(Value::Void)
                }
                (13, []) => Ok(Value::Bool(self.off.load(Ordering::Relaxed))),
                (14, [Value::Bool(v)]) => {
                    self.off.store(*v, Ordering::Relaxed);
                    Ok(Value::Void)
                }
                _ => Err(Error::InvokeFailed),
            }
        }
    }

    #[test]
    fn both_roots_deduplicate_restore_and_preserve_transparent_inputs() {
        for clickable in [true, false] {
            let rt = FakeUi {
                alpha: Mutex::new(0.4),
                raycast: AtomicBool::new(clickable),
                off: AtomicBool::new(false),
                scans: AtomicU64::new(0),
            };
            let mut cache = Cache::new(&rt).unwrap();
            cache.collect(&rt).unwrap();
            while !cache.pending.is_empty() {
                cache.collect(&rt).unwrap()
            }
            assert_eq!(cache.entries.len(), 2);
            cache.apply(&rt, Group::Hud as u8).unwrap();
            assert_eq!(*rt.alpha.lock().unwrap(), 0.);
            assert!(!rt.raycast.load(Ordering::Relaxed));
            assert!(!rt.off.load(Ordering::Relaxed));
            // Animation changed the alpha and another scan ran while hidden.
            *rt.alpha.lock().unwrap() = 0.8;
            cache.collect(&rt).unwrap();
            assert_eq!(rt.scans.load(Ordering::Relaxed), 2);
            cache.last = None;
            cache.collect(&rt).unwrap();
            while !cache.pending.is_empty() {
                cache.collect(&rt).unwrap()
            }
            assert_eq!(rt.scans.load(Ordering::Relaxed), 4);
            cache.apply(&rt, 31).unwrap();
            assert_eq!(*rt.alpha.lock().unwrap(), 0.);
            assert!(rt.off.load(Ordering::Relaxed));
            cache.apply(&rt, Group::Clash as u8).unwrap();
            assert_eq!(*rt.alpha.lock().unwrap(), 0.4);
            assert_eq!(rt.raycast.load(Ordering::Relaxed), clickable);
            cache.restore(&rt).unwrap();
            cache.restore(&rt).unwrap();
            assert!(!rt.off.load(Ordering::Relaxed));
            assert!(!cache.dirty());
        }
    }
    #[test]
    fn paths_obey_source_priority_and_exclude_subtitles() {
        for (name, expected) in [
            ("Toolbar", Some(Group::Hud)),
            ("BattleUnitView(Clone)/[Canvas]UpperUI", Some(Group::Status)),
            (
                "BattleUnitView(Clone)/[Canvas]BottomUI/SkillIcon",
                Some(Group::Clash),
            ),
            ("SkillViewCanvas/TotalDamage", Some(Group::Damage)),
            ("[Canvas]BattleRetterBoxUI", Some(Group::Frame)),
            ("BattleCutSceneUI/Subtitle", None),
            ("DialogHolder/CoinUI", None),
            ("TotalDamage/DialogText", None),
        ] {
            assert_eq!(category(&format!("{}/{name}", ROOTS[0])), expected)
        }
        assert_eq!(
            category("[Transform]BattleManager/BattleUnitView(Clone)/Body"),
            None
        );
        for bits in 0..32 {
            let groups = HiddenGroups {
                hud: bits & 1 != 0,
                status: bits & 2 != 0,
                clash: bits & 4 != 0,
                total_damage: bits & 8 != 0,
                presentation_frame: bits & 16 != 0,
            };
            assert_eq!(mask(groups), bits);
        }
    }
}

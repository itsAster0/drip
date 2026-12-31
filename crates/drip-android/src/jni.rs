//! The few functions of JNI that the border needs, written by hand. All `unsafe` code of the library is here, but for
//! one call in `priority.rs`.
//!
//! JNI is a table of functions, and each has a fixed place in it. `jni.c` compares the places below with the `jni.h` of the
//! NDK whenever the library is built.

use crate::engine::Phone;
use crate::values::{self, Say, Wants};
use drip_engine::layout::Measure;
use drip_engine::live::{Paper, Scale};
use drip_engine::release::Verify;
use drip_engine::saved::{Opened, Vault};
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::offset_of;
use std::ptr;
use std::thread::{self, ThreadId};

/// An object, a class or null, as Java gives it. Only good in the call that brought it, and on its thread.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Object(*mut c_void);

/// Java's own number for a method. Good as long as its class is loaded.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Method(*mut c_void);

// SAFETY: it's a number and nothing is read through it here. Java takes it from every thread.
unsafe impl Send for Method {}

/// How a thread calls Java. Nobody can make one here: Java gives it to each function of the border. It holds an address, so
/// Rust doesn't let it go to another thread.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Env(*const *const Table);

const NULL: Object = Object(ptr::null_mut());

impl Object {
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

type Skipped = *const c_void;

/// One input of `Call*MethodA`, matching `jvalue` in `jni.h`: 8 bytes aligned like `jlong` on both 32-bit and 64-bit targets.
#[repr(C)]
#[derive(Clone, Copy)]
union Arg {
    object: Object,
    _whole: i64,
}

#[repr(C)]
struct Table {
    _0: [Skipped; 6],
    find_class: unsafe extern "system" fn(Env, *const c_char) -> Object,
    _7: [Skipped; 7],
    throw_new: unsafe extern "system" fn(Env, Object, *const c_char) -> i32,
    _15: [Skipped; 2],
    exception_clear: unsafe extern "system" fn(Env),
    _18: [Skipped; 1],
    push_local_frame: unsafe extern "system" fn(Env, i32) -> i32,
    pop_local_frame: unsafe extern "system" fn(Env, Object) -> Object,
    new_global_ref: unsafe extern "system" fn(Env, Object) -> Object,
    delete_global_ref: unsafe extern "system" fn(Env, Object),
    _23: [Skipped; 8],
    get_object_class: unsafe extern "system" fn(Env, Object) -> Object,
    _32: [Skipped; 1],
    get_method_id: unsafe extern "system" fn(Env, Object, *const c_char, *const c_char) -> Method,
    _34: [Skipped; 2],
    call_object_method: unsafe extern "system" fn(Env, Object, Method, *const Arg) -> Object,
    _37: [Skipped; 26],
    call_void_method: unsafe extern "system" fn(Env, Object, Method, *const Arg),
    _64: [Skipped; 155],
    get_java_vm: unsafe extern "system" fn(Env, *mut Machine) -> i32,
    _220: [Skipped; 8],
    exception_check: unsafe extern "system" fn(Env) -> u8,
    new_direct_byte_buffer: unsafe extern "system" fn(Env, *mut c_void, i64) -> Object,
    get_direct_buffer_address: unsafe extern "system" fn(Env, Object) -> *mut u8,
    get_direct_buffer_capacity: unsafe extern "system" fn(Env, Object) -> i64,
}

/// Java itself, the same for all threads.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Machine(*const *const MachineTable);

#[repr(C)]
struct MachineTable {
    _0: [Skipped; 5],
    detach_current_thread: unsafe extern "system" fn(Machine) -> i32,
    get_env: unsafe extern "system" fn(Machine, *mut Env, i32) -> i32,
    attach_current_thread_as_daemon:
        unsafe extern "system" fn(Machine, *mut Env, *const c_void) -> i32,
}

/// JNI 1.6, which every Android has.
const VERSION: i32 = 0x0001_0006;

const PTR: usize = size_of::<Skipped>();

// The same numbers as in jni.c.
const _: () = {
    assert!(size_of::<Arg>() == 8);
    assert!(align_of::<Arg>() == align_of::<i64>());
    assert!(offset_of!(Table, find_class) == 6 * PTR);
    assert!(offset_of!(Table, throw_new) == 14 * PTR);
    assert!(offset_of!(Table, exception_clear) == 17 * PTR);
    assert!(offset_of!(Table, push_local_frame) == 19 * PTR);
    assert!(offset_of!(Table, pop_local_frame) == 20 * PTR);
    assert!(offset_of!(Table, new_global_ref) == 21 * PTR);
    assert!(offset_of!(Table, delete_global_ref) == 22 * PTR);
    assert!(offset_of!(Table, get_object_class) == 31 * PTR);
    assert!(offset_of!(Table, get_method_id) == 33 * PTR);
    assert!(offset_of!(Table, call_object_method) == 36 * PTR);
    assert!(offset_of!(Table, call_void_method) == 63 * PTR);
    assert!(offset_of!(Table, get_java_vm) == 219 * PTR);
    assert!(offset_of!(Table, exception_check) == 228 * PTR);
    assert!(offset_of!(Table, new_direct_byte_buffer) == 229 * PTR);
    assert!(offset_of!(Table, get_direct_buffer_address) == 230 * PTR);
    assert!(offset_of!(Table, get_direct_buffer_capacity) == 231 * PTR);
    assert!(offset_of!(MachineTable, detach_current_thread) == 5 * PTR);
    assert!(offset_of!(MachineTable, get_env) == 6 * PTR);
    assert!(offset_of!(MachineTable, attach_current_thread_as_daemon) == 7 * PTR);
};

/// What a function says when it failed and Java has an exception about it already.
const THROWN: &str = "an exception in Java";

impl Env {
    fn table(&self) -> &Table {
        // SAFETY: Java made this `Env` for the call that is running, and its table stays as long as the app runs. `jni.c` and the
        // numbers above check that the functions are where `Table` says.
        unsafe { &**self.0 }
    }

    /// Whether Java has an exception. Then only few functions may be called before the way back.
    fn thrown(self) -> bool {
        // SAFETY: this may always be called.
        unsafe { (self.table().exception_check)(self) != 0 }
    }

    /// Throws in Java when the function of the border returns. An exception that is there already stays.
    pub fn throw(self, why: &str) {
        if self.thrown() {
            return;
        }
        // Java has another UTF-8 for rare letters, and takes no 0 inside a text.
        let why: String = why
            .chars()
            .map(|letter| match letter {
                '\n' | ' '..='~' => letter,
                _ => '?',
            })
            .collect();
        let why = CString::new(why).unwrap_or_default();
        // SAFETY: no exception waits, and both texts end with a 0. The class is used only when it was found. When not, Java
        // has thrown about that.
        unsafe {
            let class =
                (self.table().find_class)(self, c"java/lang/IllegalStateException".as_ptr());
            if !class.0.is_null() {
                (self.table().throw_new)(self, class, why.as_ptr());
            }
        }
    }

    /// Copies the first bytes of a direct `ByteBuffer`.
    pub fn read(self, buffer: Object, size: usize) -> Result<Vec<u8>, String> {
        if buffer.0.is_null() {
            return Err("no bytes".into());
        }
        let table = self.table();
        // SAFETY: the object isn't null, and Kotlin's types say that it's a `ByteBuffer`. For one that isn't direct the
        // address is null (and on Android 8 the capacity is still the buffer's size, not -1).
        let (start, most) = unsafe {
            (
                (table.get_direct_buffer_address)(self, buffer),
                (table.get_direct_buffer_capacity)(self, buffer),
            )
        };
        if start.is_null() {
            return Err("not a direct buffer".into());
        }
        if !usize::try_from(most).is_ok_and(|most| size <= most) {
            return Err(format!("a buffer with {most} bytes and not {size}"));
        }
        // SAFETY: the buffer has at least `size` bytes from `start`. It lives until the border's function returns, because Java
        // holds it. Only this thread writes to it, which is here now.
        Ok(unsafe { std::slice::from_raw_parts(start, size) }.to_vec())
    }

    /// Copies all of a direct `ByteBuffer`.
    pub fn read_all(self, buffer: Object) -> Result<Vec<u8>, String> {
        if buffer.0.is_null() {
            return Err("no bytes".into());
        }
        // SAFETY: as in `read`, which looks at everything again.
        let size = unsafe { (self.table().get_direct_buffer_capacity)(self, buffer) };
        self.read(buffer, usize::try_from(size).unwrap_or(0))
    }

    /// Finds a method of an object. Java throws when there is none.
    fn method(self, of: Object, name: &CStr, kind: &CStr) -> Result<Method, String> {
        if of.0.is_null() {
            return Err("no engine".into());
        }
        if self.thrown() {
            return Err(THROWN.into());
        }
        // SAFETY: the object isn't null, so it has a class. No exception waits, and both texts end with a 0.
        let method = unsafe {
            let class = (self.table().get_object_class)(self, of);
            (self.table().get_method_id)(self, class, name.as_ptr(), kind.as_ptr())
        };
        if method.0.is_null() {
            Err(THROWN.into())
        } else {
            Ok(method)
        }
    }

    /// Gives an object with the methods `present`, `measure`, `said` and `still` of `Engine.kt`.
    pub fn phone(self, engine: Object, cap: u32, observes: bool) -> Result<Java, String> {
        Ok(Java {
            observes,
            cap,
            env: self,
            engine,
            present: self.method(engine, c"present", TAKES)?,
            measure: self.method(engine, c"measure", CHANGES)?,
            said: self.method(engine, c"said", TAKES)?,
            paper: JavaPaper {
                env: self,
                engine,
                still: self.method(engine, c"still", CHANGES)?,
            },
        })
    }

    /// Gives the methods `seal` and `unseal` of `Engine.kt`, which any thread can call.
    pub fn vault(self, engine: Object) -> Result<JavaVault, String> {
        let (seal, unseal) = (
            self.method(engine, c"seal", CHANGES)?,
            self.method(engine, c"unseal", CHANGES)?,
        );
        Ok(JavaVault {
            engine: self.shared(engine)?,
            seal,
            unseal,
            attached: None,
        })
    }

    /// Gives the method `verify` of `Updates.kt`, for every thread that Java knows. The object may not lead to a screen, because this
    /// keeps it until the next start of an engine.
    pub fn verify(self, updates: Object) -> Result<Box<Verify>, String> {
        let verify = JavaVerify {
            verify: self.method(updates, c"verify", CHANGES)?,
            updates: self.shared(updates)?,
        };
        Ok(Box::new(move |key, list, signature| {
            verify.is_good(key, list, signature)
        }))
    }

    /// Supplies the checked fields of a look to the phone.
    pub fn look_parts(self, updates: Object, parts: &[&[u8]]) -> Result<(), String> {
        let method = self.method(updates, c"lookParts", TAKES)?;
        self.give(updates, method, &values::write_parts(parts))
    }

    pub fn wants(self, updates: Object, wants: &Wants) -> Result<(), String> {
        let method = self.method(updates, c"wants", TAKES)?;
        self.give(updates, method, &values::write_wants(wants))
    }

    /// An object that stays when this call is over. `free` takes it back.
    fn shared(self, object: Object) -> Result<Shared, String> {
        if object.0.is_null() || self.thrown() {
            return Err("no object".into());
        }
        let mut machine = Machine(ptr::null());
        // SAFETY: no exception waits, and `machine` has room for what is written.
        let good = unsafe { (self.table().get_java_vm)(self, &raw mut machine) } == 0;
        // SAFETY: the object isn't null, and Java gave it to the call that is running.
        let object = unsafe { (self.table().new_global_ref)(self, object) };
        if !good || object.0.is_null() {
            return Err("Java gave no reference".into());
        }
        Ok(Shared { machine, object })
    }

    /// Calls a method with bytes that gives nothing. It has to be one of this object.
    fn give(self, object: Object, method: Method, bytes: &[u8]) -> Result<(), String> {
        self.call(bytes, |table, buffer| {
            let arg = Arg { object: buffer };
            // SAFETY: `method` was found in the class of `object` with exactly this input, and gives nothing.
            unsafe { (table.call_void_method)(self, object, method, &arg) };
            if self.thrown() {
                Err(THROWN.into())
            } else {
                Ok(())
            }
        })
    }

    /// Calls a method with bytes that gives bytes. It has to be one of this object.
    fn change(self, object: Object, method: Method, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.call(bytes, |table, buffer| {
            let arg = Arg { object: buffer };
            // SAFETY: `method` was found in the class of `object` with exactly this input, and gives an object or null.
            let changed = unsafe { (table.call_object_method)(self, object, method, &arg) };
            if self.thrown() {
                return Err(THROWN.into());
            }
            self.read_all(changed)
        })
    }

    /// Calls Java with bytes, which it can only read until it returns. What Java makes on the way is gone afterwards: these
    /// threads never go back to Java, so nobody else would clean up.
    fn call<T>(
        self,
        bytes: &[u8],
        call: impl FnOnce(&Table, Object) -> Result<T, String>,
    ) -> Result<T, String> {
        let table = self.table();
        // An exception from before, such as one from `measure`. Java can't be called with it.
        if self.thrown() {
            return Err(THROWN.into());
        }
        // SAFETY: no exception waits.
        if unsafe { (table.push_local_frame)(self, 8) } != 0 {
            return Err(THROWN.into());
        }
        // SAFETY: `bytes` lives longer than the buffer is used. `Engine.kt` gives on a buffer that can't be written to, and
        // whoever gets it reads all of it before it returns.
        let buffer = unsafe {
            (table.new_direct_byte_buffer)(
                self,
                bytes.as_ptr().cast_mut().cast(),
                bytes.len() as i64,
            )
        };
        let result = if buffer.0.is_null() {
            Err(THROWN.into())
        } else {
            call(table, buffer)
        };
        // SAFETY: it belongs to the push above, and may be called with an exception waiting. Nothing from inside is used after it.
        unsafe { (table.pop_local_frame)(self, NULL) };
        result
    }
}

/// How Java writes the types of a method that takes bytes, and of one that also gives some.
const TAKES: &CStr = c"(Ljava/nio/ByteBuffer;)V";
const CHANGES: &CStr = c"(Ljava/nio/ByteBuffer;)Ljava/nio/ByteBuffer;";

/// The renderer and the app behind `Engine.kt`, for the thread that `run` was called on.
pub struct Java {
    observes: bool,
    cap: u32,
    env: Env,
    engine: Object,
    present: Method,
    measure: Method,
    said: Method,
    paper: JavaPaper,
}

impl Java {
    fn give(&self, method: Method, bytes: &[u8]) -> Result<(), String> {
        self.env.give(self.engine, method, bytes)
    }
}

impl Phone for Java {
    fn observes(&self) -> bool {
        self.observes
    }

    fn memory_cap(&self) -> u32 {
        self.cap
    }

    fn present(&mut self, block: &[u8]) -> Result<(), String> {
        self.give(self.present, block)
    }

    fn say(&mut self, say: &Say) {
        // The exception stays, and the next `present` sees it.
        let _ = self.give(self.said, &values::write(say));
    }

    fn paper(&mut self) -> Option<&mut dyn Paper> {
        Some(&mut self.paper)
    }

    fn is_well(&mut self) -> Result<(), String> {
        if self.env.thrown() {
            return Err(THROWN.into());
        }
        Ok(())
    }
}

impl Measure for Java {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        let Some(bytes) = measure_bytes(questions) else {
            return Vec::new();
        };
        let answers = self.env.call(questions, |table, buffer| {
            let arg = Arg { object: buffer };
            // SAFETY: `measure` was found in the class of `engine` with exactly this input, and gives an object.
            let answers =
                unsafe { (table.call_object_method)(self.env, self.engine, self.measure, &arg) };
            if self.env.thrown() {
                return Err(THROWN.into());
            }
            self.env.read(answers, bytes)
        });
        answers.unwrap_or_default()
    }
}

/// What `still` draws on. `Stills` in Kotlin has its own letters, because there may be no screen.
struct JavaPaper {
    env: Env,
    engine: Object,
    still: Method,
}

impl JavaPaper {
    /// The first byte says what is asked, as in `Stills.answer`.
    fn ask(&self, what: u8, bytes: &[&[u8]]) -> Result<Vec<u8>, String> {
        let mut all = vec![what];
        bytes.iter().for_each(|it| all.extend_from_slice(it));
        self.env.change(self.engine, self.still, &all)
    }
}

impl Measure for JavaPaper {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        self.ask(1, &[questions]).unwrap_or_default()
    }
}

impl Paper for JavaPaper {
    fn scale(&mut self) -> Scale {
        let answer = self.ask(0, &[]).unwrap_or_default();
        let number = |at: usize| {
            answer
                .get(at..at + 4)?
                .try_into()
                .ok()
                .map(u32::from_le_bytes)
        };
        let unit = number(0).map_or(0.0, f32::from_bits);
        Scale {
            unit: if unit > 0.0 { unit } else { 1.0 },
            font_scale: number(4).map_or(1.0, f32::from_bits),
            short_side: number(8).map_or(0, u32::cast_signed),
            right_to_left: answer.get(12) == Some(&1),
        }
    }

    fn image(&mut self, source: &str) -> Option<[i32; 2]> {
        let answer = self.ask(2, &[source.as_bytes()]).ok()?;
        let (width, height) = answer.split_at_checked(4)?;
        let number = |bytes: &[u8]| bytes.try_into().ok().map(i32::from_le_bytes);
        Some([number(width)?, number(height)?])
    }

    fn paint(&mut self, size: [i32; 2], block: &[u8]) -> Result<String, String> {
        let [width, height] = size.map(i32::to_le_bytes);
        let answer = self.ask(3, &[&width, &height, block])?;
        let (good, text) = answer.split_first().ok_or("no picture came")?;
        let text = String::from_utf8_lossy(text).into_owned();
        if *good == 1 { Ok(text) } else { Err(text) }
    }
}

/// Each answer is three 32-bit numbers. Checked so a bogus count cannot wrap on 32-bit targets.
fn measure_bytes(questions: &[u8]) -> Option<usize> {
    let count = questions
        .first_chunk()
        .map_or(0, |count| u32::from_le_bytes(*count));
    usize::try_from(count).ok()?.checked_mul(12)
}

/// An object that any thread can use.
struct Shared {
    machine: Machine,
    object: Object,
}

// SAFETY: `Machine` and a global reference are the same on every thread. An `Env` belongs to one thread, so it's asked for again in
// each call and never kept.
unsafe impl Send for Shared {}

impl Shared {
    fn machine(&self) -> &MachineTable {
        // SAFETY: Java made it, and its table stays as long as the app runs. `jni.c` checks the places.
        unsafe { &**self.machine.0 }
    }

    /// How this thread calls Java. `None` when Java doesn't know the thread.
    fn env(&self) -> Option<Env> {
        let mut env = Env(ptr::null());
        // SAFETY: this may always be called, and `env` has room for what is written.
        let known = unsafe { (self.machine().get_env)(self.machine, &raw mut env, VERSION) } == 0;
        known.then_some(env)
    }

    /// Only for `drop` of whoever has this.
    fn free(&self, env: Env) {
        // SAFETY: the reference is from `new_global_ref`, and nobody uses it after this. It may be called with an exception.
        unsafe { (env.table().delete_global_ref)(env, self.object) };
    }
}

/// The phone's check of a signature.
struct JavaVerify {
    updates: Shared,
    verify: Method,
}

impl JavaVerify {
    fn is_good(&self, key: &[u8], list: &[u8], signature: &[u8]) -> bool {
        let Some(env) = self.updates.env() else {
            return false;
        };
        let asked = values::write_parts(&[key, list, signature]);
        env.change(self.updates.object, self.verify, &asked)
            .is_ok_and(|said| said == [1])
    }
}

impl Drop for JavaVerify {
    fn drop(&mut self) {
        // Only threads of Java have releases. For any other the object stays, which is safe.
        if let Some(env) = self.updates.env() {
            self.updates.free(env);
        }
    }
}

/// The phone's secure store. It opens values on the engine's thread, and then goes to the one that writes files, which Java
/// doesn't know yet.
pub struct JavaVault {
    engine: Shared,
    seal: Method,
    unseal: Method,
    /// The thread that this made known to Java, and that it has to take back.
    attached: Option<ThreadId>,
}

impl JavaVault {
    /// How this thread calls Java.
    fn env(&mut self) -> Option<Env> {
        if let Some(env) = self.engine.env() {
            return Some(env);
        }
        let mut env = Env(ptr::null());
        // SAFETY: as above, and no name for the thread is fine.
        let good = unsafe {
            (self.engine.machine().attach_current_thread_as_daemon)(
                self.engine.machine,
                &raw mut env,
                ptr::null(),
            )
        };
        if good != 0 {
            return None;
        }
        self.attached = Some(thread::current().id());
        Some(env)
    }

    fn change(&mut self, method: Method, bytes: &[u8]) -> Option<Vec<u8>> {
        let env = self.env()?;
        let changed = env.change(self.engine.object, method, bytes);
        // On the writer's thread nobody else would take it away.
        if self.attached == Some(thread::current().id()) && env.thrown() {
            // SAFETY: this may always be called.
            unsafe { (env.table().exception_clear)(env) };
        }
        changed.ok()
    }
}

impl Vault for JavaVault {
    fn seal(&mut self, value: &[u8]) -> Option<Vec<u8>> {
        self.change(self.seal, value)
    }

    fn open(&mut self, sealed: &[u8]) -> Opened {
        let Some(mut value) = self.change(self.unseal, sealed) else {
            return Opened::NotNow;
        };
        // The byte at the end says whether there is a value.
        match value.pop() {
            Some(1) => Opened::Value(value),
            Some(0) if value.is_empty() => Opened::Gone,
            _ => Opened::NotNow,
        }
    }
}

impl Drop for JavaVault {
    fn drop(&mut self) {
        if let Some(env) = self.env() {
            self.engine.free(env);
        }
        // Android ends an app when a thread ends that Java still knows. The engine's own thread belongs to Java.
        if self.attached == Some(thread::current().id()) {
            // SAFETY: this thread was made known by `env`, and no function of Java runs on it now.
            unsafe { (self.engine.machine().detach_current_thread)(self.engine.machine) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_count_overflow_is_refused() {
        assert_eq!(measure_bytes(&[]), Some(0));
        assert_eq!(measure_bytes(&3u32.to_le_bytes()), Some(36));
        let max = measure_bytes(&u32::MAX.to_le_bytes());
        assert_eq!(max.is_none(), size_of::<usize>() == 4);
        let big = measure_bytes(&(0x2000_0000u32).to_le_bytes());
        assert_eq!(big.is_none(), size_of::<usize>() == 4);
    }

    #[test]
    fn a_build_for_the_store_keeps_all_that_is_called_from_here() {
        let keeps = include_str!("../../../android/keep.pro");
        let own = include_str!("jni.rs").split("#[cfg(test)]").next().unwrap();
        let calls = own.split("self.method(").skip(1);
        let names = calls.filter_map(|it| it.split_once("c\"")?.1.split('"').next());
        let names: Vec<&str> = names.collect();
        assert!(names.len() >= 8, "{names:?}");
        for name in names {
            assert!(
                keeps.contains(&format!(" {name}(")),
                "android/keep.pro lacks `{name}`"
            );
        }
    }
}

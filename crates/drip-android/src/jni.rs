//! The few functions of JNI that the border needs, written by hand. All `unsafe` code of the library is here.
//!
//! JNI is a table of functions, and each has a fixed place in it. `jni.c` compares the places below with the `jni.h` of the
//! NDK whenever the library is built.

use crate::engine::Phone;
use drip_engine::layout::Measure;
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::offset_of;
use std::ptr;

/// An object, a class or null, as Java gives it. Only good in the call that brought it, and on its thread.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Object(*mut c_void);

/// Java's own number for a method. Good as long as its class is loaded.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Method(*mut c_void);

/// How a thread calls Java. Nobody can make one here: Java gives it to each function of the border. It holds an address, so
/// Rust doesn't let it go to another thread.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Env(*const *const Table);

const NULL: Object = Object(ptr::null_mut());

type Skipped = *const c_void;

#[repr(C)]
struct Table {
    _0: [Skipped; 6],
    find_class: unsafe extern "system" fn(Env, *const c_char) -> Object,
    _7: [Skipped; 7],
    throw_new: unsafe extern "system" fn(Env, Object, *const c_char) -> i32,
    _15: [Skipped; 4],
    push_local_frame: unsafe extern "system" fn(Env, i32) -> i32,
    pop_local_frame: unsafe extern "system" fn(Env, Object) -> Object,
    _21: [Skipped; 10],
    get_object_class: unsafe extern "system" fn(Env, Object) -> Object,
    _32: [Skipped; 1],
    get_method_id: unsafe extern "system" fn(Env, Object, *const c_char, *const c_char) -> Method,
    _34: [Skipped; 2],
    call_object_method: unsafe extern "system" fn(Env, Object, Method, *const Object) -> Object,
    _37: [Skipped; 26],
    call_void_method: unsafe extern "system" fn(Env, Object, Method, *const Object),
    _64: [Skipped; 164],
    exception_check: unsafe extern "system" fn(Env) -> u8,
    new_direct_byte_buffer: unsafe extern "system" fn(Env, *mut c_void, i64) -> Object,
    get_direct_buffer_address: unsafe extern "system" fn(Env, Object) -> *mut u8,
    get_direct_buffer_capacity: unsafe extern "system" fn(Env, Object) -> i64,
}

// The same numbers as in jni.c.
const _: () = {
    // An input of a method is a `jvalue` of 8 bytes, so one object can stand for it.
    assert!(size_of::<Object>() == 8);
    assert!(offset_of!(Table, find_class) == 6 * 8);
    assert!(offset_of!(Table, throw_new) == 14 * 8);
    assert!(offset_of!(Table, push_local_frame) == 19 * 8);
    assert!(offset_of!(Table, pop_local_frame) == 20 * 8);
    assert!(offset_of!(Table, get_object_class) == 31 * 8);
    assert!(offset_of!(Table, get_method_id) == 33 * 8);
    assert!(offset_of!(Table, call_object_method) == 36 * 8);
    assert!(offset_of!(Table, call_void_method) == 63 * 8);
    assert!(offset_of!(Table, exception_check) == 228 * 8);
    assert!(offset_of!(Table, new_direct_byte_buffer) == 229 * 8);
    assert!(offset_of!(Table, get_direct_buffer_address) == 230 * 8);
    assert!(offset_of!(Table, get_direct_buffer_capacity) == 231 * 8);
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
        // answers are null and -1.
        let (start, most) = unsafe {
            (
                (table.get_direct_buffer_address)(self, buffer),
                (table.get_direct_buffer_capacity)(self, buffer),
            )
        };
        if start.is_null() || !usize::try_from(most).is_ok_and(|most| size <= most) {
            return Err(format!("a buffer with {most} bytes and not {size}"));
        }
        // SAFETY: the buffer has at least `size` bytes from `start`. It lives until the border's function returns, because Java
        // holds it. Only this thread writes to it, which is here now.
        Ok(unsafe { std::slice::from_raw_parts(start, size) }.to_vec())
    }

    /// Gives an object with the methods `present` and `measure` of `Engine.kt`.
    pub fn phone(self, engine: Object) -> Result<Java, String> {
        if engine.0.is_null() {
            return Err("no engine".into());
        }
        // SAFETY: the object isn't null, and no exception waits: this is the first thing that `run` does.
        let class = unsafe { (self.table().get_object_class)(self, engine) };
        let method = |name: &CStr, kind: &CStr| {
            // SAFETY: an object always has a class, and both texts end with a 0. After a method that wasn't found, `?` below
            // leaves without another call.
            let method =
                unsafe { (self.table().get_method_id)(self, class, name.as_ptr(), kind.as_ptr()) };
            if method.0.is_null() {
                Err(THROWN)
            } else {
                Ok(method)
            }
        };
        Ok(Java {
            env: self,
            engine,
            present: method(c"present", c"(Ljava/nio/ByteBuffer;)V")?,
            measure: method(c"measure", c"(Ljava/nio/ByteBuffer;)Ljava/nio/ByteBuffer;")?,
        })
    }
}

/// The renderer behind `Engine.kt`, for the thread that `run` was called on.
pub struct Java {
    env: Env,
    engine: Object,
    present: Method,
    measure: Method,
}

impl Java {
    /// Calls Kotlin with bytes, which it can only read until it returns. What Java makes on the way is gone afterwards: this
    /// thread never goes back to Java, so nobody else would clean up.
    fn call<T>(
        &self,
        bytes: &[u8],
        call: impl FnOnce(&Table, Object) -> Result<T, String>,
    ) -> Result<T, String> {
        let (env, table) = (self.env, self.env.table());
        // An exception from before, such as one from `measure`. Java can't be called with it.
        if env.thrown() {
            return Err(THROWN.into());
        }
        // SAFETY: no exception waits.
        if unsafe { (table.push_local_frame)(env, 8) } != 0 {
            return Err(THROWN.into());
        }
        // SAFETY: `bytes` lives longer than the buffer is used. `Engine.kt` gives on a buffer that can't be written to, and the
        // renderer reads all of it before it returns.
        let buffer = unsafe {
            (table.new_direct_byte_buffer)(
                env,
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
        unsafe { (table.pop_local_frame)(env, NULL) };
        result
    }
}

impl Phone for Java {
    fn present(&mut self, block: Vec<u8>) -> Result<(), String> {
        self.call(&block, |table, buffer| {
            // SAFETY: `present` was found in the class of `engine` with exactly this input, and gives nothing.
            unsafe { (table.call_void_method)(self.env, self.engine, self.present, &buffer) };
            if self.env.thrown() {
                Err(THROWN.into())
            } else {
                Ok(())
            }
        })
    }
}

impl Measure for Java {
    fn measure(&mut self, questions: &[u8]) -> Vec<u8> {
        // Each answer is three numbers.
        let count = questions
            .first_chunk()
            .map_or(0, |count| u32::from_le_bytes(*count));
        let answers = self.call(questions, |table, buffer| {
            // SAFETY: `measure` was found in the class of `engine` with exactly this input, and gives an object.
            let answers =
                unsafe { (table.call_object_method)(self.env, self.engine, self.measure, &buffer) };
            if self.env.thrown() {
                return Err(THROWN.into());
            }
            self.env.read(answers, count as usize * 12)
        });
        answers.unwrap_or_default()
    }
}

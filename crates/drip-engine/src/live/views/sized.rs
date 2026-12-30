//! A `sized` box: builds its child view once its own inner width and height are known, and again when they change.

use super::*;

pub(super) struct SizedBox {
    /// The view that told `sized`.
    pub owner: u32,
    pub node: Id,
    /// The start that calls `body(width, height)`.
    pub start: u32,
    pub function: Held,
    /// The child view built by `body`, or `NONE` before the first known size.
    pub view: u32,
    pub worn: Worn,
    /// Inner pixel size and pixel scale for which `view` was built last.
    pub last_size: Option<[i32; 2]>,
    pub last_unit: f32,
    /// True when the function changed and `view` must rebuild even at the same size.
    pub function_changed: bool,
    /// How many times this box rebuilt in the current `present`, capped at 2 so changing sizes come to rest.
    pub rebuilt: u8,
}

impl SizedBox {
    pub fn new(owner: u32, node: Id, start: u32, function: Held, worn: Worn) -> Self {
        SizedBox {
            owner,
            node,
            start,
            function,
            view: NONE,
            worn,
            last_size: None,
            last_unit: 0.0,
            function_changed: false,
            rebuilt: 0,
        }
    }

    pub fn put_in(&mut self, node: Id) {
        if self.node != node {
            self.node = node;
            self.last_size = None;
        }
    }

    pub fn leave(&mut self) {
        self.node = NONE;
        self.last_size = None;
    }

    pub fn each_held(&self, each: &mut dyn FnMut(Held)) {
        each(self.function);
    }
}

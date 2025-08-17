use std::{
    ops::{Deref, DerefMut},
    ptr,
};

pub trait RetainValue<T> {
    fn retain_value<F>(&mut self, f: F)
    where
        F: FnMut(T) -> Option<T>;
    fn retain_mut_leak<F>(&mut self, f: F)
    where
        F: FnMut(&mut T) -> bool;
    fn retain_mut_value<F>(&mut self, f: F)
    where
        F: FnMut(&mut TakeCell<T>);
    fn retain_mut_value_another<F>(&mut self, f: F)
    where
        F: FnMut(&mut TakeRef<T>);
}

// Vec: [Kept, Kept, Hole, Hole, Hole, Hole, Unchecked, Unchecked]
//      |<-              processed len   ->| ^- next to check
//                  |<-  deleted cnt     ->|
//      |<-              original_len                          ->|
// Kept: Elements which predicate returns true on.
// Hole: Moved or dropped element slot.
// Unchecked: Unchecked valid elements.
//
// This drop guard will be invoked when predicate or `drop` of element panicked.
// It shifts unchecked elements to cover holes and `set_len` to the correct length.
// In cases when predicate and `drop` never panic, it will be optimized out.
struct BackshiftOnDrop<'a, T> {
    v: &'a mut Vec<T>,
    processed_len: usize,
    deleted_cnt: usize,
    original_len: usize,
}

impl<T> Drop for BackshiftOnDrop<'_, T> {
    fn drop(&mut self) {
        if self.deleted_cnt > 0 {
            // SAFETY: Trailing unchecked items must be valid since we never touch them.
            unsafe {
                ptr::copy(
                    self.v.as_ptr().add(self.processed_len),
                    self.v
                        .as_mut_ptr()
                        .add(self.processed_len - self.deleted_cnt),
                    self.original_len - self.processed_len,
                );
            }
        }
        // SAFETY: After filling holes, all items are in contiguous memory.
        unsafe {
            self.v.set_len(self.original_len - self.deleted_cnt);
        }
    }
}

impl<T> RetainValue<T> for Vec<T> {
    /// Retains only the elements specified by the predicate, passing the owned element to it.
    /// # Panic Safety
    /// If the predicate panics, the element that is being processed will always be removed from the vector.
    /// There will never be a hole slot in the vector or a memory leak, unless the panic is aborted.
    fn retain_value<F>(&mut self, mut f: F)
    where
        F: FnMut(T) -> Option<T>,
    {
        let original_len = self.len();

        if original_len == 0 {
            // Empty case: explicit return allows better optimization, vs letting compiler infer it
            return;
        }

        // Avoid double drop if the drop guard is not executed,
        // since we may make some holes during the process.
        unsafe { self.set_len(0) };

        let mut g = BackshiftOnDrop {
            v: self,
            processed_len: 0,
            deleted_cnt: 0,
            original_len,
        };

        fn process_loop<F, T, const DELETED: bool>(
            original_len: usize,
            f: &mut F,
            g: &mut BackshiftOnDrop<'_, T>,
        ) where
            F: FnMut(T) -> Option<T>,
        {
            while g.processed_len != original_len {
                // SAFETY: Unchecked element must be valid.
                let cur = unsafe { g.v.as_mut_ptr().add(g.processed_len) };
                // SAFETY: We never touch the content of `cur` again after reading, because the content in `cur` is invalid now.
                // However, `cur` is still a valid pointer to a blank memory.
                let element = unsafe { ptr::read(cur) };
                // Advance early to avoid double drop if `f` panicked.
                g.processed_len += 1;
                g.deleted_cnt += 1;
                match f(element) {
                    None => {
                        // We already advanced the counter.
                        if DELETED {
                            continue;
                        } else {
                            break;
                        }
                    }
                    Some(element) => {
                        // This means we don't want to delete this element, so we should restore the counter.
                        g.processed_len -= 1;
                        g.deleted_cnt -= 1;
                        if DELETED {
                            // SAFETY: `deleted_cnt` > 0, so the hole slot must not overlap with current element.
                            // We use write for move, and never touch this element again.
                            unsafe {
                                let hole_slot =
                                    g.v.as_mut_ptr().add(g.processed_len - g.deleted_cnt);
                                ptr::write(hole_slot, element);
                            }
                        } else {
                            // If there is not a hole slot, we move it back to the current position
                            // The element may be changed, so we should always write it back.
                            // SAFETY: `cur` is a valid pointer to a blank memory.
                            unsafe {
                                ptr::write(cur, element);
                            };
                        }
                        g.processed_len += 1;
                    }
                }
            }
        }

        // Stage 1: Nothing was deleted.
        process_loop::<F, T, false>(original_len, &mut f, &mut g);

        // Stage 2: Some elements were deleted.
        process_loop::<F, T, true>(original_len, &mut f, &mut g);

        // All item are processed. This can be optimized to `set_len` by LLVM.
        drop(g);
    }

    /// Retains only the elements specified by the predicate, passing a mutable reference to it, leaking other elements
    /// # Panic Safety
    /// If the predicate panics, the element that is being processed will always be leaked and removed from the vector,
    /// There will never be a hole slot in the vector, unless the panic is aborted.
    fn retain_mut_leak<F>(&mut self, mut f: F)
    where
        F: FnMut(&mut T) -> bool,
    {
        let original_len = self.len();

        if original_len == 0 {
            // Empty case: explicit return allows better optimization, vs letting compiler infer it
            return;
        }

        // Avoid double drop if the drop guard is not executed,
        // since we may make some holes during the process.
        unsafe { self.set_len(0) };

        let mut g = BackshiftOnDrop {
            v: self,
            processed_len: 0,
            deleted_cnt: 0,
            original_len,
        };

        fn process_loop<F, T, const DELETED: bool>(
            original_len: usize,
            f: &mut F,
            g: &mut BackshiftOnDrop<'_, T>,
        ) where
            F: FnMut(&mut T) -> bool,
        {
            while g.processed_len != original_len {
                // SAFETY: Unchecked element must be valid.
                let cur = unsafe { &mut *g.v.as_mut_ptr().add(g.processed_len) };
                // Advance early to avoid double drop if `f` panicked.
                g.processed_len += 1;
                g.deleted_cnt += 1;
                if !f(cur) {
                    // Leak the element here.
                    // We already advanced the counter.
                    if DELETED {
                        continue;
                    } else {
                        break;
                    }
                }
                // This means we don't want to delete this element, so we should restore the counter.
                g.processed_len -= 1;
                g.deleted_cnt -= 1;
                if DELETED {
                    // SAFETY: `deleted_cnt` > 0, so the hole slot must not overlap with current element.
                    // We use write for move, and never touch this element again.
                    unsafe {
                        let hole_slot = g.v.as_mut_ptr().add(g.processed_len - g.deleted_cnt);
                        ptr::copy_nonoverlapping(cur, hole_slot, 1);
                    }
                }
                g.processed_len += 1;
            }
        }

        // Stage 1: Nothing was deleted.
        process_loop::<F, T, false>(original_len, &mut f, &mut g);

        // Stage 2: Some elements were deleted.
        process_loop::<F, T, true>(original_len, &mut f, &mut g);

        // All item are processed. This can be optimized to `set_len` by LLVM.
        drop(g);
    }

    /// Remove the elements that have been taken in the predicate from the vector.
    /// # Panic Safety
    /// Even if the predicate panics, the element that is being processed will be correctly retained or removed
    /// according to the validity of the `TakeCell`.
    /// There will never be a hole slot in the vector or a memory leak, unless the panic is aborted.
    fn retain_mut_value<F>(&mut self, mut f: F)
    where
        F: FnMut(&mut TakeCell<T>),
    {
        struct BackshiftOnDrop<'a, T> {
            v: &'a mut Vec<T>,
            processed_len: usize,
            deleted_cnt: usize,
            original_len: usize,
            take_cell: TakeCell<T>,
            processed: bool,
        }

        impl<T> Drop for BackshiftOnDrop<'_, T> {
            fn drop(&mut self) {
                if !self.processed && !self.take_cell.is_valid() {
                    self.deleted_cnt += 1;
                    self.processed_len += 1;
                }
                if self.deleted_cnt > 0 {
                    // SAFETY: Trailing unchecked items must be valid since we never touch them.
                    unsafe {
                        ptr::copy(
                            self.v.as_ptr().add(self.processed_len),
                            self.v
                                .as_mut_ptr()
                                .add(self.processed_len - self.deleted_cnt),
                            self.original_len - self.processed_len,
                        );
                    }
                }
                // SAFETY: After filling holes, all items are in contiguous memory.
                unsafe {
                    self.v.set_len(self.original_len - self.deleted_cnt);
                }
            }
        }

        let original_len = self.len();

        if original_len == 0 {
            // Empty case: explicit return allows better optimization, vs letting compiler infer it
            return;
        }

        // Avoid double drop if the drop guard is not executed,
        // since we may make some holes during the process.
        unsafe { self.set_len(0) };

        let mut g = BackshiftOnDrop {
            v: self,
            processed_len: 0,
            deleted_cnt: 0,
            original_len,
            take_cell: unsafe { TakeCell::new(ptr::null_mut()) }, // Placeholder, will be replaced in the loop
            processed: false,
        };

        fn process_loop<F, T, const DELETED: bool>(
            original_len: usize,
            f: &mut F,
            g: &mut BackshiftOnDrop<'_, T>,
        ) where
            F: FnMut(&mut TakeCell<T>),
        {
            while g.processed_len != original_len {
                // SAFETY: Unchecked element must be valid.
                let cur = unsafe { g.v.as_mut_ptr().add(g.processed_len) };
                let take_cell = unsafe { TakeCell::new(cur) };
                g.processed = false; // Reset processed flag for each element
                g.take_cell = take_cell; // Update the take_cell reference
                f(&mut g.take_cell);
                if !g.take_cell.is_valid() {
                    // Advance early to avoid double drop if `f` panicked.
                    g.processed_len += 1;
                    g.deleted_cnt += 1;
                    g.processed = true; // Mark as processed
                    // We already advanced the counter.
                    if DELETED {
                        continue;
                    } else {
                        break;
                    }
                }
                if DELETED {
                    // SAFETY: `deleted_cnt` > 0, so the hole slot must not overlap with current element.
                    // We use write for move, and never touch this element again.
                    unsafe {
                        let hole_slot = g.v.as_mut_ptr().add(g.processed_len - g.deleted_cnt);
                        ptr::copy_nonoverlapping(cur, hole_slot, 1);
                    }
                }
                g.processed_len += 1;
                g.processed = true; // Mark as processed
            }
        }

        // Stage 1: Nothing was deleted.
        process_loop::<F, T, false>(original_len, &mut f, &mut g);

        // Stage 2: Some elements were deleted.
        process_loop::<F, T, true>(original_len, &mut f, &mut g);

        // All item are processed. This can be optimized to `set_len` by LLVM.
        drop(g);
    }

    fn retain_mut_value_another<F>(&mut self, mut f: F)
    where
        F: FnMut(&mut TakeRef<T>),
    {
        struct BackshiftOnDrop<'a, T> {
            v: &'a mut Vec<T>,
            processed_len: usize,
            deleted_cnt: usize,
            original_len: usize,
            take_ref: TakeRef<'a, T>,
            processed: bool,
        }

        impl<T> Drop for BackshiftOnDrop<'_, T> {
            fn drop(&mut self) {
                if !self.processed && !self.take_ref.is_valid() {
                    self.deleted_cnt += 1;
                    self.processed_len += 1;
                }
                if self.deleted_cnt > 0 {
                    // SAFETY: Trailing unchecked items must be valid since we never touch them.
                    unsafe {
                        ptr::copy(
                            self.v.as_ptr().add(self.processed_len),
                            self.v
                                .as_mut_ptr()
                                .add(self.processed_len - self.deleted_cnt),
                            self.original_len - self.processed_len,
                        );
                    }
                }
                // SAFETY: After filling holes, all items are in contiguous memory.
                unsafe {
                    self.v.set_len(self.original_len - self.deleted_cnt);
                }
            }
        }

        let original_len = self.len();

        if original_len == 0 {
            // Empty case: explicit return allows better optimization, vs letting compiler infer it
            return;
        }

        // Avoid double drop if the drop guard is not executed,
        // since we may make some holes during the process.
        unsafe { self.set_len(0) };

        let mut g = BackshiftOnDrop {
            v: self,
            processed_len: 0,
            deleted_cnt: 0,
            original_len,
            // SAFETY: `original_len` is always greater than 0, so the loop will always run at least once.
            // Therefore, this `none` will definitely be replaced.
            take_ref: unsafe { TakeRef::new_none() },
            processed: false,
        };

        fn process_loop<F, T, const DELETED: bool>(
            original_len: usize,
            f: &mut F,
            g: &mut BackshiftOnDrop<'_, T>,
        ) where
            F: FnMut(&mut TakeRef<T>),
        {
            while g.processed_len != original_len {
                // SAFETY: Unchecked element must be valid.
                let cur = unsafe { &mut *g.v.as_mut_ptr().add(g.processed_len) };
                let take_ref = TakeRef::new(cur);
                g.processed = false; // Reset processed flag for each element
                g.take_ref = take_ref; // Update the take_cell reference
                f(&mut g.take_ref);
                if !g.take_ref.is_valid() {
                    // Advance early to avoid double drop if `f` panicked.
                    g.processed_len += 1;
                    g.deleted_cnt += 1;
                    g.processed = true; // Mark as processed
                    // We already advanced the counter.
                    if DELETED {
                        continue;
                    } else {
                        break;
                    }
                }
                if DELETED {
                    // SAFETY: `deleted_cnt` > 0, so the hole slot must not overlap with current element.
                    // We use write for move, and never touch this element again.
                    unsafe {
                        let hole_slot = g.v.as_mut_ptr().add(g.processed_len - g.deleted_cnt);
                        ptr::copy_nonoverlapping(
                            g.take_ref.value.as_deref().unwrap_unchecked(),
                            hole_slot,
                            1,
                        );
                    }
                }
                g.processed_len += 1;
                g.processed = true; // Mark as processed
            }
        }

        // Stage 1: Nothing was deleted.
        process_loop::<F, T, false>(original_len, &mut f, &mut g);

        // Stage 2: Some elements were deleted.
        process_loop::<F, T, true>(original_len, &mut f, &mut g);

        // All item are processed. This can be optimized to `set_len` by LLVM.
        drop(g);
    }
}

pub struct TakeRef<'a, T> {
    value: Option<&'a mut T>,
}

impl<'a, T> TakeRef<'a, T> {
    fn new(value: &'a mut T) -> Self {
        TakeRef { value: Some(value) }
    }

    /// # Safety
    /// The caller must ensure the `TakeRef` will never be used.
    unsafe fn new_none() -> Self {
        TakeRef { value: None }
    }

    /// # Safety
    /// - The caller must ensure that `TakeRef` is not taken before calling this method.
    /// - The caller must ensure that the `TakeRef` is not used after taking the inner value.
    pub unsafe fn take_inner(&mut self) -> T {
        debug_assert!(self.is_valid(), "TakeRef is already taken");
        // SAFETY: We ensure that `value` is some.
        let inner = unsafe { ptr::read(self.value.take().unwrap_unchecked()) };
        inner
    }

    pub fn is_valid(&self) -> bool {
        self.value.is_some()
    }
}

impl<'a, T> Deref for TakeRef<'a, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        debug_assert!(self.is_valid(), "TakeRef is already taken");
        // SAFETY: We ensure that `value` is some.
        unsafe { self.value.as_deref().unwrap_unchecked() }
    }
}

impl<'a, T> DerefMut for TakeRef<'a, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        debug_assert!(self.is_valid(), "TakeRef is already taken");
        // SAFETY: We ensure that `value` is some.
        unsafe { self.value.as_deref_mut().unwrap_unchecked() }
    }
}

pub struct TakeCell<T> {
    value: *mut T,
}

impl<T> TakeCell<T> {
    /// # Safety
    /// The caller must ensure one of the following rules:
    /// - the `value` is valid and will not be used after calling `take_inner`.
    /// - the `value` is null, and will be set to a valid pointer before calling `take_inner` or dereferencing it.
    unsafe fn new(value: *mut T) -> Self {
        TakeCell { value }
    }
    /// # Safety
    /// - The caller must ensure that `TakeCell` is not taken before calling this method.
    /// - The caller must ensure that the `TakeCell` is not used after taking the inner value.
    pub unsafe fn take_inner(&mut self) -> T {
        debug_assert!(self.is_valid(), "TakeCell is already taken");
        // SAFETY: We ensure that `value` is valid and not null.
        let inner = unsafe { ptr::read(self.value) };
        self.value = ptr::null_mut(); // Mark as taken
        inner
    }
    pub fn is_valid(&self) -> bool {
        !self.value.is_null()
    }
}

impl<T> Deref for TakeCell<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        debug_assert!(self.is_valid(), "TakeCell is already taken");
        // SAFETY: We ensure that `value` is valid and not null.
        unsafe { &*self.value }
    }
}

impl<T> DerefMut for TakeCell<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        debug_assert!(self.is_valid(), "TakeCell is already taken");
        // SAFETY: We ensure that `value` is valid and not null.
        unsafe { &mut *self.value }
    }
}

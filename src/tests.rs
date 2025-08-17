use std::{panic::catch_unwind, ptr};

use crate::vec::RetainValue;

#[derive(Debug, PartialEq, Eq)]
pub struct Mem(pub String);
impl Drop for Mem {
    fn drop(&mut self) {
        println!("Mem dropped: {}, ptr: {:p}", self.0, self.0.as_ptr());
    }
}

fn set_simple_panic() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(s) = info.payload().downcast_ref::<String>() {
            println!("panic occurred: {s}");
        } else {
            println!("panic occurred");
        }
    }));
}

pub mod retain_mut {
    use std::panic::AssertUnwindSafe;

    use super::*;
    pub fn basic(f: impl FnOnce(&mut Vec<Mem>, &mut Vec<Mem>)) {
        let result = vec![Mem("Apple".to_string()), Mem("Dig".to_string())];
        let mut list = vec![
            Mem("Apple".to_string()),
            Mem("Banana".to_string()),
            Mem("Cherry".to_string()),
        ];
        let mut finished_list = Vec::new();
        println!("---------------------------retain_value----------------------------");
        f(&mut list, &mut finished_list);
        println!("---------------------------drop finished_list----------------------------");
        drop(finished_list);
        assert_eq!(list, result);
        println!("-------------------------------drop list--------------------------------");
        drop(list);
        println!("-------------------------------drop result--------------------------------");
        drop(result);
    }

    pub fn memory_leak(f: impl FnOnce(&mut Vec<Mem>, &mut Vec<Mem>), result: Vec<Mem>) {
        let mut list = vec![
            Mem("Apple".to_string()),
            Mem("Banana".to_string()),
            Mem("Cherry".to_string()),
        ];
        let mut finished_list = Vec::new();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            println!("---------------------------retain_value----------------------------");
            f(&mut list, &mut finished_list);
        }));
        let _ = std::panic::take_hook();
        println!("---------------------------drop finished_list----------------------------");
        drop(finished_list);
        assert_eq!(list, result);
        println!("-------------------------------drop list--------------------------------");
        drop(list);
        println!("-------------------------------drop result--------------------------------");
        drop(result);
    }
}

mod retain_value {
    use super::*;
    #[test]
    fn basic() {
        let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
            list.retain_value(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    finished_list.push(s);
                    None
                } else if s.0 == "Apple" {
                    Some(s)
                } else {
                    Some(Mem("Dig".to_string()))
                }
            });
        };
        retain_mut::basic(f);
    }

    #[test]
    fn memory_leak_1() {
        let result = vec![Mem("Cherry".to_string())];
        let f = |list: &mut Vec<Mem>, _finished_list: &mut Vec<Mem>| {
            list.retain_value(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    set_simple_panic();
                    panic!();
                    // Some(s)
                } else if s.0 == "Apple" {
                    None
                } else {
                    Some(Mem("Dig".to_string()))
                }
            });
        };
        retain_mut::memory_leak(f, result);
    }
}

#[test]
fn test_retain_leak() {
    let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
        list.retain_mut_leak(|s| {
            println!("Check: {}", s.0);
            if s.0 == "Banana" {
                let str = unsafe { ptr::read(s) };
                finished_list.push(str);
                false
            } else if s.0 == "Apple" {
                true
            } else {
                println!("replace '{}' with 'Dig'", s.0);
                *s = Mem("Dig".to_string());
                true
            }
        });
    };
    retain_mut::basic(f);
}

mod retain_mut_value_1 {
    use super::*;
    #[test]
    fn basic() {
        let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
            list.retain_mut_value(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    let str = unsafe { s.take_inner() };
                    finished_list.push(str);
                } else if s.0 == "Apple" {
                    // do nothing here
                } else {
                    println!("replace '{}' with 'Dig'", s.0);
                    **s = Mem("Dig".to_string());
                }
            })
        };
        retain_mut::basic(f);
    }

    #[test]
    fn memory_leak_1() {
        let result = vec![Mem("Dig".to_string()), Mem("Cherry".to_string())];

        let f = |list: &mut Vec<Mem>, _finished_list: &mut Vec<Mem>| {
            list.retain_mut_value(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    let _str = unsafe { s.take_inner() };
                    set_simple_panic();
                    panic!();
                } else if s.0 == "Cherry" {
                } else {
                    println!("replace '{}' with 'Dig'", s.0);
                    **s = Mem("Dig".to_string());
                }
            });
        };
        retain_mut::memory_leak(f, result);
    }

    #[test]
    fn memory_leak_2() {
        let result = vec![Mem("Cherry".to_string())];
        let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
            list.retain_mut_value(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Cherry" {
                    set_simple_panic();
                    panic!();
                } else {
                    let str = unsafe { s.take_inner() };
                    finished_list.push(str);
                }
            });
        };
        retain_mut::memory_leak(f, result);
    }
}

mod retain_mut_value_another {
    use super::*;
    #[test]
    fn basic() {
        let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
            list.retain_mut_value_another(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    let str = unsafe { s.take_inner() };
                    finished_list.push(str);
                } else if s.0 == "Apple" {
                    // do nothing here
                } else {
                    println!("replace '{}' with 'Dig'", s.0);
                    **s = Mem("Dig".to_string());
                }
            })
        };
        retain_mut::basic(f);
    }

    #[test]
    fn memory_leak_1() {
        let result = vec![Mem("Dig".to_string()), Mem("Cherry".to_string())];

        let f = |list: &mut Vec<Mem>, _finished_list: &mut Vec<Mem>| {
            list.retain_mut_value_another(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Banana" {
                    let _str = unsafe { s.take_inner() };
                    set_simple_panic();
                    panic!();
                } else if s.0 == "Cherry" {
                } else {
                    println!("replace '{}' with 'Dig'", s.0);
                    **s = Mem("Dig".to_string());
                }
            });
        };
        retain_mut::memory_leak(f, result);
    }

    #[test]
    fn memory_leak_2() {
        let result = vec![Mem("Cherry".to_string())];
        let f = |list: &mut Vec<Mem>, finished_list: &mut Vec<Mem>| {
            list.retain_mut_value_another(|s| {
                println!("Check: {}", s.0);
                if s.0 == "Cherry" {
                    set_simple_panic();
                    panic!();
                } else {
                    let str = unsafe { s.take_inner() };
                    finished_list.push(str);
                }
            });
        };
        retain_mut::memory_leak(f, result);
    }
}

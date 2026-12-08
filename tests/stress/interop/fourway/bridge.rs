unsafe extern "C" {
    fn swift_step(x: i32) -> i32;
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_step(x: i32) -> i32 {
    unsafe { swift_step(x + 4) - 21 }
}

#[repr(C)]
pub struct FourwayValue {
    count: i32,
    tag: i32,
    scale: f64,
}

const _: () = {
    assert!(std::mem::size_of::<FourwayValue>() == 16);
    assert!(std::mem::align_of::<FourwayValue>() == 8);
    assert!(std::mem::offset_of!(FourwayValue, count) == 0);
    assert!(std::mem::offset_of!(FourwayValue, tag) == 4);
    assert!(std::mem::offset_of!(FourwayValue, scale) == 8);
};

mod transform {
    use super::FourwayValue;

    pub(super) enum Rule {
        Amplify { factor: f64 },
        Identity,
    }

    pub(super) trait Apply {
        type Value;
        fn apply(self, value: Self::Value) -> Self::Value;
    }

    impl Apply for Rule {
        type Value = FourwayValue;

        fn apply(self, value: FourwayValue) -> FourwayValue {
            match self {
                Self::Amplify { factor } => FourwayValue {
                    tag: value.tag.wrapping_sub(1),
                    scale: value.scale * factor,
                    ..value
                },
                Self::Identity => value,
            }
        }
    }

    pub(super) fn apply(rule: impl Apply<Value = FourwayValue>, value: FourwayValue) -> FourwayValue {
        rule.apply(value)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_transform(value: FourwayValue) -> FourwayValue {
    let rule = if value.tag < 0 {
        transform::Rule::Amplify { factor: 2.0 }
    } else {
        transform::Rule::Identity
    };
    transform::apply(rule, value)
}

mod batch {
    pub(super) struct Batch<'a, const N: usize>(&'a [i32; N]);

    impl<'a, const N: usize> Batch<'a, N> {
        pub(super) fn new(values: &'a [i32; N]) -> Self {
            Self(values)
        }

        pub(super) fn score(&self) -> Result<i32, &'static str> {
            self.0.iter().enumerate().try_fold(0_i32, |sum, (index, &value)| {
                let unsigned = u32::try_from(value).map_err(|_| "negative input")?;
                let weight = i32::try_from(index + 1).map_err(|_| "index overflow")?;
                let term = (unsigned as i32).checked_mul(weight).ok_or("term overflow")?;
                sum.checked_add(term).ok_or("sum overflow")
            })
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_advanced(value: i32) -> i32 {
    let input = [value, 2, 3];
    batch::Batch::new(&input).score().unwrap_or(-20)
}

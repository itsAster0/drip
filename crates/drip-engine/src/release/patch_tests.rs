use super::tests::{release, signed, start};
use super::{Download, Next, Release, Releases, Want, packed_file_path, patch};
use crate::saved::pretend::Pretend;

fn pair() -> (Release, Release, Vec<u8>) {
    let text = "abcd".repeat(120);
    let old = release(3, &[&text]);
    let new = release(4, &[&format!("{text}!")]);
    let bytes = patch::make(&old.files[0], &new.files[0]);
    (old, new, bytes)
}

fn get(next: Next) -> Want {
    let Next::Get(want) = next else {
        panic!("expected another request")
    };
    want
}

fn begin(phone: &mut Releases, new: &Release) -> (Download, Want) {
    let (mut look, _) = Download::new(phone, None);
    look.piece(phone, 0, &signed(&new.list)).unwrap();
    let want = get(look.ended(phone, None).unwrap());
    (look, want)
}

#[test]
fn even_a_server_that_always_sends_bad_patches_updates_in_one_look() {
    let (old, new, bytes) = pair();
    let file = new.list.files[0];
    for problem in [
        "none", "missing", "cut", "long", "wrong", "space", "base", "order",
    ] {
        let disk = Pretend::new(1);
        let (mut phone, _) = start(&disk, old.list.clone());
        let mut base = old.files[0].clone();
        if problem == "base" {
            base[0] ^= 1;
        }
        phone.keep_module(base.into());
        let (mut look, want) = begin(&mut phone, &new);
        assert_eq!(
            want.path,
            format!("patches/{}/{}.gz", old.list.files[0].name, file.name)
        );
        assert_eq!(want.most, u64::from(file.size - 1));
        assert!(want.spare && want.etag.is_none() && !want.preview_list);
        let mut next = if problem == "missing" {
            look.missing(&mut phone).unwrap()
        } else {
            let mut body = bytes.clone();
            match problem {
                "cut" => {
                    body.pop();
                }
                "wrong" => body[37] ^= 1,
                "long" => body.resize(file.size as usize, 0),
                "space" => disk.world().space = 0,
                _ => {}
            }
            look.piece(&mut phone, u64::from(problem == "order"), &body)
                .unwrap();
            let next = look.ended(&mut phone, None).unwrap();
            disk.world().space = usize::MAX;
            next
        };
        if problem != "none" {
            assert_eq!(get(next).path, packed_file_path(file.name), "{problem}");
            look.piece(&mut phone, 0, &new.files[0]).unwrap();
            next = look.ended(&mut phone, None).unwrap();
        }
        assert_eq!(next, Next::Ready);
        assert_eq!(start(&disk, old.list.clone()).1, Some(new.clone()));
    }
}

#[test]
fn a_partial_whole_module_never_asks_for_a_patch() {
    let (old, new, _) = pair();
    let disk = Pretend::new(10);
    let (mut phone, _) = start(&disk, old.list.clone());
    phone.keep_module(old.files[0].clone().into());
    let (mut look, _) = begin(&mut phone, &new);
    look.missing(&mut phone).unwrap();
    look.piece(&mut phone, 0, &new.files[0][..20]).unwrap();
    let (mut phone, _) = start(&disk, old.list);
    phone.keep_module(old.files[0].clone().into());
    let (_, want) = begin(&mut phone, &new);
    assert!(want.path.starts_with("files/") && !want.path.ends_with(".gz"));
    assert_eq!(want.from, 20);
}

#[test]
fn power_loss_at_each_write_of_a_patch_leaves_only_whole_releases() {
    let (old, new, bytes) = pair();
    for part in [0, 49, 100] {
        for step in 0..100 {
            let disk = Pretend::new(step);
            let (mut phone, _) = start(&disk, old.list.clone());
            phone.keep_module(old.files[0].clone().into());
            let (mut look, _) = begin(&mut phone, &new);
            disk.world().left = step as usize;
            disk.world().part = part;
            look.piece(&mut phone, 0, &bytes).unwrap();
            let next = look.ended(&mut phone, None);
            let stopped = disk.world().stopped;
            disk.world().lose_power();
            disk.world().restart();
            let (_, runs) = start(&disk, old.list.clone());
            if !stopped {
                assert_eq!(next, Ok(Next::Ready));
                assert_eq!(runs, Some(new.clone()));
                break;
            }
            assert!(runs.is_none() || runs.as_ref() == Some(&new));
            assert!(step < 99);
        }
    }
}

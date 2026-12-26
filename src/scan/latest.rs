use std::sync::{Arc, Condvar, Mutex};

struct State<T> {
    value: Option<T>,
    is_closed: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
}

pub struct Writer<T>(Arc<Shared<T>>);

pub struct Reader<T>(Arc<Shared<T>>);

pub fn latest<T>() -> (Writer<T>, Reader<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            value: None,
            is_closed: false,
        }),
        changed: Condvar::new(),
    });
    (Writer(shared.clone()), Reader(shared))
}

impl<T> Writer<T> {
    pub fn replace(&self, value: T) {
        let outdated = self.0.state.lock().unwrap().value.replace(value);
        self.0.changed.notify_all();
        drop(outdated);
    }
}

impl<T> Drop for Writer<T> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().is_closed = true;
        self.0.changed.notify_all();
    }
}

impl<T> Reader<T> {
    pub fn take(&self) -> Option<T> {
        self.0.state.lock().unwrap().value.take()
    }

    pub fn wait(&self) -> Option<T> {
        let state = self.0.state.lock().unwrap();
        let is_pending = |state: &mut State<T>| state.value.is_none() && !state.is_closed;
        let mut state = self.0.changed.wait_while(state, is_pending).unwrap();
        state.value.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_values_are_replaced_instead_of_piling_up() {
        let (writer, reader) = latest();
        let first = Arc::new(1);
        writer.replace(first.clone());
        writer.replace(Arc::new(2));
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(reader.wait().as_deref(), Some(&2));
        assert!(reader.take().is_none());
        writer.replace(Arc::new(3));
        drop(writer);
        assert_eq!(reader.wait().as_deref(), Some(&3));
        assert!(reader.wait().is_none());
    }
}

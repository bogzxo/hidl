//! The tasks that a machine knows. A finished one stays until no script can ask for it any more, so there may be thousands of
//! them. Those that a round still has to look at are listed apart. So a round costs as much as there is to do in it, and
//! nothing for what was done before.
use crate::task::{TaskId, TaskRecord};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
    sync::Arc,
};

type Records = BTreeMap<TaskId, Arc<TaskRecord>>;

#[derive(Clone, Default)]
pub(super) struct Tasks {
    all: Records,
    /// Every task that nobody was told of yet. One that was told of since then may still be in here until [`Self::tidy`].
    /// Started calls aren't, as [`Calls`](super::apart::Calls) has a list of its own.
    open: BTreeSet<TaskId>,
}

impl Deref for Tasks {
    type Target = Records;
    fn deref(&self) -> &Records {
        &self.all
    }
}

impl FromIterator<Arc<TaskRecord>> for Tasks {
    fn from_iter<I: IntoIterator<Item = Arc<TaskRecord>>>(records: I) -> Self {
        let mut tasks = Self::default();
        records.into_iter().for_each(|record| tasks.insert(record));
        tasks
    }
}

impl Tasks {
    pub(super) fn insert(&mut self, record: Arc<TaskRecord>) {
        if !record.delivered {
            self.open.insert(record.id);
        }
        self.all.insert(record.id, record);
    }
    pub(super) fn get_mut(&mut self, id: &TaskId) -> Option<&mut Arc<TaskRecord>> {
        self.all.get_mut(id)
    }
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut Arc<TaskRecord>> {
        self.all.values_mut()
    }
    pub(super) fn remove(&mut self, id: &TaskId) {
        self.all.remove(id);
        self.open.remove(id);
    }
    pub(super) fn retain(&mut self, stays: impl FnMut(&TaskId, &mut Arc<TaskRecord>) -> bool) {
        self.all.retain(stays);
    }
    /// This one is a started call, or puts such together. Whoever looks after those tells of it.
    pub(super) fn is_call(&mut self, id: &TaskId) {
        self.open.remove(id);
    }
    /// Those that nobody was told of yet, in the order in which they began.
    pub(super) fn open(&self) -> impl Iterator<Item = &Arc<TaskRecord>> {
        let records = self.open.iter().filter_map(|id| self.all.get(id));
        records.filter(|record| !record.delivered)
    }
    /// Changes some of [`Self::open`].
    pub(super) fn change_open(&mut self, mut change: impl FnMut(&mut Arc<TaskRecord>)) {
        for id in &self.open {
            if let Some(record) = self.all.get_mut(id).filter(|record| !record.delivered) {
                change(record);
            }
        }
    }
    /// Takes those that were told of off the list.
    pub(super) fn tidy(&mut self) {
        self.open.retain(|id| self.all.get(id).is_some_and(|record| !record.delivered));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskStatus;

    fn task(number: u32) -> Arc<TaskRecord> {
        Arc::new(TaskRecord {
            id: TaskId::new(0, number),
            name: String::new(),
            descriptor: None,
            program: None,
            owner: None,
            cancel: Default::default(),
            deliver_after_tick: 0,
            deadline_tick: None,
            deadline_nanos: None,
            combinator: None,
            status: TaskStatus::Running,
            delivered: false,
            output: String::new(),
        })
    }

    #[test]
    fn a_round_only_looks_at_what_nobody_was_told_of() {
        let mut tasks: Tasks = (0..6).map(task).collect();
        let open = |tasks: &Tasks| tasks.open().map(|record| record.id.spawn_seq).collect::<Vec<_>>();
        Arc::make_mut(tasks.get_mut(&TaskId::new(0, 1)).unwrap()).delivered = true;
        tasks.is_call(&TaskId::new(0, 2));
        tasks.remove(&TaskId::new(0, 3));
        assert_eq!(open(&tasks), [0, 4, 5]);
        let mut seen = 0;
        tasks.change_open(|_| seen += 1);
        assert_eq!(seen, 3);
        // One that is through stays for those who ask for it, but no round goes past it any more.
        tasks.tidy();
        assert_eq!((tasks.len(), tasks.open.len()), (5, 3));
        // A tick that is played again begins with what was open then.
        let again: Tasks = tasks.values().cloned().collect();
        assert_eq!(open(&again), [0, 2, 4, 5]);
    }
}

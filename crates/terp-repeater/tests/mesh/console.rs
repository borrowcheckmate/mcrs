//! The serial console of a simulated node.
use embedded_io_async::{ErrorType, Read, Write};
use std::{
    cell::RefCell, collections::VecDeque, convert::Infallible, future::poll_fn, rc::Rc, task::Poll,
};

/// CLI input that the test types into a node, and what the node answers.
#[derive(Clone, Default)]
pub struct SimConsole(pub Rc<RefCell<VecDeque<u8>>>, pub Rc<RefCell<Vec<u8>>>);

impl ErrorType for SimConsole {
    type Error = Infallible;
}

impl Read for SimConsole {
    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Infallible> {
        poll_fn(|_| match self.0.borrow_mut().pop_front() {
            Some(byte) => {
                buffer[0] = byte;
                Poll::Ready(Ok(1))
            }
            None => Poll::Pending,
        })
        .await
    }
}

impl Write for SimConsole {
    async fn write(&mut self, buffer: &[u8]) -> Result<usize, Infallible> {
        self.1.borrow_mut().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    async fn flush(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

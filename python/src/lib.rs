//! Python bindings: thin wrappers, the rest is in `python/zugzip/__init__.py`.

use pyo3::prelude::*;

#[pymodule]
mod _zugzip {
    use std::fs::File;
    use std::io::{self, BufWriter, Write};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
    use std::thread::JoinHandle;

    use pyo3::exceptions::PyValueError;
    use pyo3::prelude::*;
    use pyo3::types::PyBytes;
    use zugzip::{Error, Options, Stats};

    #[pymodule_export]
    #[allow(non_upper_case_globals)]
    const __version__: &str = env!("CARGO_PKG_VERSION");

    /// Text bytes, packed bytes, games, and pieces kept as text.
    type Numbers = (u64, u64, u64, u64);

    fn numbers(stats: &Stats) -> Numbers {
        (stats.text_bytes, stats.packed_bytes, stats.games, stats.odd)
    }

    fn raise(error: Error) -> PyErr {
        match error {
            Error::Io(error) => error.into(),
            _ => PyValueError::new_err(error.to_string()),
        }
    }

    #[pyfunction]
    fn pack<'py>(py: Python<'py>, data: &[u8]) -> Bound<'py, PyBytes> {
        let packed = py.detach(|| zugzip::pack(data));
        PyBytes::new(py, &packed)
    }

    #[pyfunction]
    fn unpack<'py>(py: Python<'py>, data: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
        let text = py.detach(|| zugzip::unpack(data)).map_err(raise)?;
        Ok(PyBytes::new(py, &text))
    }

    /// A file being written, which stops when Python wants to stop.
    struct Watched<'a> {
        file: BufWriter<File>,
        stop: &'a Mutex<Option<PyErr>>,
    }

    impl Write for Watched<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.stop.lock().is_ok_and(|stop| stop.is_none()) {
                self.file.write(bytes)
            } else {
                Err(io::Error::other("stopped by Python"))
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }

    /// Packs or unpacks a file, telling `progress` after each block. An exception there, or Ctrl+C, stops the work.
    #[pyfunction]
    #[allow(clippy::too_many_arguments)]
    fn convert(
        py: Python<'_>,
        packs: bool,
        source: PathBuf,
        target: PathBuf,
        threads: usize,
        block_size: usize,
        check: bool,
        progress: Option<Py<PyAny>>,
    ) -> PyResult<Numbers> {
        let options = Options { threads, block_size, check };
        let stop = Mutex::new(None);
        let result = py.detach(|| {
            let input = File::open(source)?;
            let mut output = Watched { file: BufWriter::with_capacity(1 << 20, File::create(target)?), stop: &stop };
            let tell = |stats: &Stats| {
                let told = Python::attach(|py| {
                    py.check_signals()?;
                    progress.as_ref().map(|call| call.call1(py, (numbers(stats),))).transpose()
                });
                if let (Err(error), Ok(mut stop)) = (told, stop.lock()) {
                    stop.get_or_insert(error);
                }
            };
            if packs {
                zugzip::pack_stream(input, &mut output, &options, tell)
            } else {
                zugzip::unpack_stream(input, &mut output, &options, tell)
            }
        });
        match stop.into_inner() {
            Ok(Some(error)) => Err(error),
            _ => result.map(|stats| numbers(&stats)).map_err(raise),
        }
    }

    /// Sends each block of text to whoever is reading.
    struct Sender(SyncSender<Vec<u8>>);

    impl Write for Sender {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    type Work = (Receiver<Vec<u8>>, JoinHandle<Result<Stats, Error>>);

    /// The text of a packed file, one block after another. The next blocks are unpacked while Python uses this one.
    #[pyclass(frozen)]
    struct Blocks {
        work: Mutex<Option<Work>>,
    }

    #[pymethods]
    impl Blocks {
        #[new]
        fn new(path: PathBuf, threads: usize) -> PyResult<Self> {
            let input = File::open(path)?;
            let (sender, receiver) = sync_channel(1);
            let options = Options { threads, ..Options::default() };
            let worker =
                std::thread::spawn(move || zugzip::unpack_stream(input, &mut Sender(sender), &options, |_| {}));
            Ok(Self { work: Mutex::new(Some((receiver, worker))) })
        }

        /// The next block, or nothing at the end of the file.
        fn next<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
            let block = py.detach(|| {
                let Ok(mut work) = self.work.lock() else { return Err(Error::Damaged) };
                let Some((receiver, _)) = work.as_ref() else { return Ok(None) };
                if let Ok(block) = receiver.recv() {
                    return Ok(Some(block));
                }
                match work.take().map(|(_, worker)| worker.join()) {
                    Some(Ok(result)) => result.map(|_| None),
                    _ => Err(Error::Damaged),
                }
            });
            Ok(block.map_err(raise)?.map(|block| PyBytes::new(py, &block)))
        }

        /// Stops unpacking. Returns at once; the work ends after the blocks that already started.
        fn close(&self) {
            if let Ok(mut work) = self.work.lock() {
                *work = None;
            }
        }
    }

    /// Runs the command and returns its exit code.
    #[pyfunction]
    fn run_cli(py: Python<'_>, arguments: Vec<String>) -> u8 {
        py.detach(|| zugzip::cli::run(arguments, &mut std::io::stdout(), &mut std::io::stderr()))
    }
}

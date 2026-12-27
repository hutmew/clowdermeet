//! Where macOS asks for the bytes of a file.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use gpui_kit::Task;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVAssetResourceLoader, AVAssetResourceLoaderDelegate, AVAssetResourceLoadingRequest, AVURLAsset,
};
use objc2_foundation::{NSData, NSError, NSString, NSURLErrorDomain};

use super::{Answer, Loader};

pub struct Ivars {
    loader: Loader,
    content_type: &'static str,
    /// macOS asks on it, and gets its answers on it.
    queue: DispatchRetained<DispatchQueue>,
    questions: Mutex<Option<Questions>>,
}

/// Those that still wait for bytes, and the work for each. None in `Ivars` once the player is gone.
type Questions = Vec<(Question, Task<()>)>;

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and there is no `Drop` here.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl AVAssetResourceLoaderDelegate for Delegate {
        #[unsafe(method(resourceLoader:shouldWaitForLoadingOfRequestedResource:))]
        fn asked(
            &self,
            _: &AVAssetResourceLoader,
            question: &AVAssetResourceLoadingRequest,
        ) -> bool {
            self.answer(&Question::new(question))
        }

        #[unsafe(method(resourceLoader:didCancelLoadingRequest:))]
        fn cancelled(&self, _: &AVAssetResourceLoader, question: &AVAssetResourceLoadingRequest) {
            let question = Question::new(question);
            self.with_questions(|questions| questions.retain(|(one, _)| *one != question));
        }
    }
);

impl Delegate {
    /// For an asset whose address nobody else can read. Keep it: the asset does not.
    pub fn serve(asset: &AVURLAsset, loader: Loader, content_type: &'static str) -> Retained<Self> {
        let queue = DispatchQueue::new("clowdermeet.recording", DispatchQueueAttr::SERIAL);
        let this = Self::alloc().set_ivars(Ivars {
            loader,
            content_type,
            queue: queue.clone(),
            questions: Mutex::new(Some(Vec::new())),
        });
        // SAFETY: this is the initializer of NSObject.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the queue is a serial one, and the delegate is not bound to a thread.
        unsafe {
            let delegate = ProtocolObject::from_ref(&*this);
            asset
                .resourceLoader()
                .setDelegate_queue(Some(delegate), Some(&queue));
        }
        this
    }

    /// Nothing is read for the player any more, from this moment on.
    pub fn close(&self) {
        let questions = &self.ivars().questions;
        *questions.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn with_questions<T>(&self, work: impl FnOnce(&mut Questions) -> T) -> Option<T> {
        let questions = &self.ivars().questions;
        let mut questions = questions.lock().unwrap_or_else(PoisonError::into_inner);
        questions.as_mut().map(work)
    }

    fn answer(&self, question: &Question) -> bool {
        let Ivars {
            loader,
            content_type,
            queue,
            ..
        } = self.ivars();
        question.describe(content_type, loader.size());
        self.with_questions(|questions| {
            questions.retain(|(_, answering)| !answering.is_ready());
            let part = question.part(loader.size());
            let to = OnQueue {
                question: question.clone(),
                queue: queue.clone(),
            };
            questions.push((question.clone(), loader.answer(part, to)));
        })
        .is_some()
    }
}

#[derive(Clone, PartialEq)]
struct Question(Retained<AVAssetResourceLoadingRequest>);

// SAFETY: apart from counting its references, which any thread may do, it is only used on the queue of the delegate.
unsafe impl Send for Question {}

impl Question {
    fn new(question: &AVAssetResourceLoadingRequest) -> Self {
        Self(objc2::Message::retain(question))
    }

    /// The first question also wants to know what the file is.
    fn describe(&self, content_type: &str, size: u64) {
        // SAFETY: called on the queue of the delegate, and before the question is answered.
        unsafe {
            if let Some(about) = self.0.contentInformationRequest() {
                about.setContentType(Some(&NSString::from_str(content_type)));
                about.setContentLength(size as i64);
                about.setByteRangeAccessSupported(true);
            }
        }
    }

    fn part(&self, size: u64) -> Range<u64> {
        // SAFETY: called on the queue of the delegate.
        unsafe {
            let Some(data) = self.0.dataRequest() else {
                return 0..0;
            };
            let begin = u64::try_from(data.requestedOffset()).unwrap_or(0).min(size);
            let length = u64::try_from(data.requestedLength()).unwrap_or(0);
            match data.requestsAllDataToEndOfResource() {
                true => begin..size,
                false => begin..begin.saturating_add(length).min(size),
            }
        }
    }

    fn give(&self, bytes: Vec<u8>) {
        // SAFETY: called on the queue of the delegate, and before `end`.
        unsafe {
            if let Some(data) = self.0.dataRequest() {
                data.respondWithData(&NSData::from_vec(bytes));
            }
        }
    }

    fn end(&self, is_whole: bool) {
        // SAFETY: called on the queue of the delegate, and once.
        unsafe {
            if is_whole {
                self.0.finishLoading();
            } else {
                let lost = NSError::errorWithDomain_code_userInfo(NSURLErrorDomain, LOST, None);
                self.0.finishLoadingWithError(Some(&lost));
            }
        }
    }
}

/// `NSURLErrorNetworkConnectionLost`. Nobody reads it: `Loader::failure` knows more.
const LOST: isize = -1005;

struct OnQueue {
    question: Question,
    queue: DispatchRetained<DispatchQueue>,
}

impl OnQueue {
    fn run(&self, work: impl FnOnce(&Question) + Send + 'static) {
        let question = self.question.clone();
        self.queue.exec_async(move || {
            // SAFETY: as above. macOS may have given up meanwhile.
            if !unsafe { question.0.isCancelled() } {
                work(&question);
            }
        });
    }
}

impl Answer for OnQueue {
    fn give(&mut self, bytes: Vec<u8>) {
        self.run(move |question| question.give(bytes));
    }

    fn end(self, is_whole: bool) {
        self.run(move |question| question.end(is_whole));
    }
}

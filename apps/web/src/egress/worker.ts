// Passes the pictures of a camera on as they come, and tells the page about each. Only from here can the media
// server be asked for a whole picture.
type Way = {
  readable: ReadableStream;
  writable: WritableStream;
  options: MessagePort;
  sendKeyFrameRequest(): Promise<void>;
};

addEventListener("rtctransform", (event) => {
  const { transformer } = event as Event & { transformer: Way };
  const page = transformer.options;
  page.onmessage = () => void transformer.sendKeyFrameRequest();
  const tell = new TransformStream({
    transform(picture, passed) {
      passed.enqueue(picture);
      page.postMessage(null);
    },
  });
  void transformer.readable.pipeThrough(tell).pipeTo(transformer.writable);
});

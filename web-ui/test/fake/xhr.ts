/** A manually driven upload. The fake records the body unchanged and exposes browser progress events. */
export class FakeUpload {
  readonly upload = new EventTarget() as EventTarget & { onprogress?: (event: ProgressEvent) => void };
  method = '';
  path = '';
  headers = new Headers();
  body?: File;
  timeout = 0;
  status = 0;
  responseText = '';
  onload?: () => void;
  onloadend?: () => void;
  onerror?: () => void;
  onabort?: () => void;

  constructor(private readonly onSend: (request: FakeUpload) => void) {}

  open(method: string, path: string) { this.method = method; this.path = path; }
  setRequestHeader(name: string, value: string) { this.headers.set(name, value); }

  send(body: File) {
    this.body = body;
    this.onSend(this);
  }

  progress(loaded: number, total: number) {
    this.upload.onprogress?.(new ProgressEvent('progress', { lengthComputable: true, loaded, total }));
  }

  respond(status: number, body: unknown) {
    this.status = status;
    this.responseText = JSON.stringify(body);
    this.onload?.();
    this.onloadend?.();
  }

  resetConnection() {
    this.onerror?.();
    this.onloadend?.();
  }

  abort() {
    this.onabort?.();
    this.onloadend?.();
  }
}

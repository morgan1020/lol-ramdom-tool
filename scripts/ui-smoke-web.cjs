// Run before React initializes, including when testing a blocked Storage getter.
const { contextBridge } = require('electron');

contextBridge.executeInMainWorld({
  args: [process.argv.includes('--deny-test-storage')],
  func: (denyStorage) => {
    if (denyStorage) {
      Object.defineProperty(window, 'localStorage', {
        get() { throw new DOMException('Storage disabled by fixture', 'SecurityError'); }
      });
    }
    const fixture = { sent: [], copied: '', failNext: false };
    window.testSite = fixture;
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async value => { fixture.copied = value; } }
    });
    window.fetch = async (url, options) => {
      const destination = new URL(url);
      if (destination.origin !== 'https://discord.com' || options?.method !== 'POST' ||
          !/^\/api\/webhooks\/\d+\/synthetic_test_only$/.test(destination.pathname)) {
        throw new Error('測試網頁禁止連線至外部服務');
      }
      fixture.sent.push({
        destination: destination.pathname.split('/')[3],
        message: JSON.parse(options.body)
      });
      const failed = fixture.failNext;
      fixture.failNext = false;
      return Response.json(failed ? {} : { id: String(fixture.sent.length) }, { status: failed ? 503 : 200 });
    };
  }
});

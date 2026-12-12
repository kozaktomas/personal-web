import { describe, expect, it } from 'vitest';
import { MSG_NETWORK, parseResponse } from './api';

const CAPTCHA = { token: 'tok', d3: 31, d0: 3, lower: 2, upper: 4 };

describe('parseResponse', () => {
  it('accepts a 200 with a message', () => {
    expect(parseResponse(200, { status: 'ok', message: 'Done' })).toEqual({ kind: 'success', message: 'Done' });
  });

  it('accepts a 422 and a 502 body', () => {
    const body = { status: 'error', errors: [{ field: 'name', message: 'x' }], form_errors: ['y'], captcha: CAPTCHA };
    for (const status of [422, 502]) {
      expect(parseResponse(status, body)).toEqual({
        kind: 'rejected',
        errors: [{ field: 'name', message: 'x' }],
        formErrors: ['y'],
        captcha: CAPTCHA,
      });
    }
  });

  it('turns the message of a 4xx into a failure', () => {
    for (const status of [400, 403, 413, 415, 429]) {
      expect(parseResponse(status, { status: 'error', message: 'No.' })).toEqual({ kind: 'failed', message: 'No.' });
    }
  });

  it('falls back to the network message for unexpected bodies', () => {
    const failed = { kind: 'failed', message: MSG_NETWORK };
    const bad: [number, unknown][] = [
      [200, null],
      [200, { status: 'error', message: 'x' }],
      [200, { status: 'ok' }],
      [422, { status: 'error', errors: [], form_errors: [] }],
      [422, { status: 'error', errors: [{ field: 'phone', message: 'x' }], form_errors: [], captcha: CAPTCHA }],
      [422, { status: 'error', errors: [], form_errors: [1], captcha: CAPTCHA }],
      [422, { status: 'error', errors: [], form_errors: [], captcha: { ...CAPTCHA, d3: '31' } }],
      [422, { status: 'error', errors: [], form_errors: [], captcha: { ...CAPTCHA, d0: -1 } }],
      [422, { status: 'error', errors: [], form_errors: [], captcha: { ...CAPTCHA, token: '' } }],
      [502, '<html>Bad Gateway</html>'],
      [502, null],
      [429, null],
      [404, []],
      [500, { status: 'error', message: 'Internal' }],
      [503, null],
    ];
    for (const [status, body] of bad) {
      expect(parseResponse(status, body), `${String(status)} ${JSON.stringify(body)}`).toEqual(failed);
    }
  });
});

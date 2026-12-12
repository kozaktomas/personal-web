import { afterEach, describe, expect, it } from 'vitest';
import { clearBody, setBody } from './test-support/dom';
import { resolveTarget, syncTrigger, toggle } from './collapse';

describe('collapse', () => {
  afterEach(() => {
    clearBody();
  });

  it('resolves only #id references to existing elements', () => {
    setBody('<a id="trigger"></a><div id="panel"></div><div id="1 [x"></div>');
    const trigger = document.getElementById('trigger');
    if (trigger === null) throw new Error('no trigger');
    expect(resolveTarget(trigger, '#panel')?.id).toBe('panel');
    expect(resolveTarget(trigger, '#1 [x')?.id).toBe('1 [x');
    expect(resolveTarget(trigger, '#missing')).toBeNull();
    expect(resolveTarget(trigger, '#')).toBeNull();
    expect(resolveTarget(trigger, 'panel')).toBeNull();
    expect(resolveTarget(trigger, '/resume#panel')).toBeNull();
    expect(resolveTarget(trigger, null)).toBeNull();
  });

  it('toggles the target and syncs the trigger', () => {
    const trigger = document.createElement('a');
    const target = document.createElement('div');
    expect(toggle(trigger, target)).toBe(true);
    expect(target.className).toBe('in');
    expect(trigger.getAttribute('aria-expanded')).toBe('true');
    expect(toggle(trigger, target)).toBe(false);
    expect(target.className).toBe('');
    expect(trigger.className).toBe('collapsed');
    syncTrigger(trigger, true);
    expect(trigger.className).toBe('');
    expect(trigger.getAttribute('aria-expanded')).toBe('true');
  });
});

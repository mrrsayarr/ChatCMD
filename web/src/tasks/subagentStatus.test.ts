import { beforeEach, describe, expect, it } from 'vitest';
import { setAppLanguage } from '../i18n';
import { subagentDispatchFacts, subagentFactRows } from './subagentPresentation';
import { subagentStatusText } from './TaskTurnBubble';

beforeEach(() => { setAppLanguage('en', false); });

describe('subagent status details', () => {
  it('shows retry attempt and terminal timeout reason', () => {
    expect(subagentStatusText({ attempt: 2, terminalReason: 'child heartbeat lease expired' }, 'Timed out'))
      .toBe('Timed out · Attempt 2 · child heartbeat lease expired');
  });
});

describe('subagent dispatch facts', () => {
  it('never promotes a requested or picker model to the effective model', () => {
    const agent = { status: 'completed', requestedModel: 'GPT-Requested', effectiveModel: 'GPT-Requested', effectiveModelVerified: false, dispatchRoute: 'extensionFallback' };
    const facts = subagentDispatchFacts(agent);
    expect(facts.requestedModel).toBe('GPT-Requested');
    expect(facts.effectiveModel).toBeNull();
    expect(facts.effectiveModelVerified).toBe(false);
    expect(subagentFactRows(agent)).toContainEqual({ key: 'effectiveModel', label: 'Effective model', value: 'Unknown' });
  });

  it('shows verified effective model, actual route, and work outcome independently', () => {
    const facts = subagentDispatchFacts({ status: 'completed', requestedModel: 'GPT-Requested', effectiveModel: ' GPT-Actual ', effectiveModelVerified: true, dispatchMode: 'samplingTools', workOutcome: 'partial' });
    expect(facts).toMatchObject({ requestedModel: 'GPT-Requested', effectiveModel: 'GPT-Actual', effectiveModelVerified: true, dispatchRoute: 'samplingTools', outcome: 'partial' });
  });

  it('keeps blank verified models, unknown routes, and unknown outcomes unknown', () => {
    const facts = subagentDispatchFacts({ status: 'weird', requestedModel: '  ', effectiveModel: ' ', effectiveModelVerified: true, dispatchRoute: 'somewhereElse' });
    expect(facts).toEqual({ requestedModel: null, dispatchRoute: 'unknown', effectiveModel: null, effectiveModelVerified: false, outcome: 'unknown' });
    expect(subagentFactRows({ status: 'weird' }).map((row) => row.value)).toEqual(['Unknown', 'Unknown', 'Unknown', 'Unknown']);
  });

  it('never turns lifecycle completed into a work outcome', () => {
    const facts = subagentDispatchFacts({ status: 'completed', dispatchRoute: 'samplingTools' });
    expect(facts.outcome).toBe('unknown');
    expect(subagentFactRows({ status: 'completed' })).toContainEqual({ key: 'outcome', label: 'Outcome', value: 'Unknown' });
    expect(subagentDispatchFacts({ status: 'running' }).outcome).toBe('unknown');
    expect(subagentDispatchFacts({ status: 'completed', workOutcome: 'completed', workOutcomeProvenance: 'legacyDefault' }).outcome).toBe('unknown');
    expect(subagentDispatchFacts({ status: 'completed', workOutcome: 'completed', workOutcomeProvenance: 'agentDeclared' }).outcome).toBe('completed');
  });

  it('keeps the browser effective model unknown even when a payload claims verification', () => {
    const facts = subagentDispatchFacts({ status: 'completed', effectiveModel: 'GPT-Picker', effectiveModelVerified: true, dispatchRoute: 'extensionFallback' });
    expect(facts.effectiveModel).toBeNull();
    expect(facts.effectiveModelVerified).toBe(false);
  });

  it('localizes each fact independently in Vietnamese', () => {
    setAppLanguage('vi', false);
    const rows = subagentFactRows({ status: 'completed', requestedModel: 'GPT-Requested', dispatchRoute: 'extensionFallback', workOutcome: 'partial' });
    expect(rows).toEqual([
      { key: 'requestedModel', label: 'Gợi ý model', value: 'GPT-Requested' },
      { key: 'dispatchRoute', label: 'Tuyến dispatch', value: 'Dự phòng bằng extension trình duyệt' },
      { key: 'effectiveModel', label: 'Model thực tế', value: 'Chưa xác định' },
      { key: 'outcome', label: 'Kết quả', value: 'Hoàn thành một phần' },
    ]);
  });
});

import { WebGLRenderer } from 'three';

// Check the initialized backend, not just navigator.gpu (an adapter can be unavailable).
export function rendererName(renderer) {
  return renderer.backend?.isWebGPUBackend ? 'WebGPU' : 'WebGL 2';
}

export function releaseRenderer(renderer) {
  if (!renderer) return;
  const device = renderer.backend?.device;
  renderer.onDeviceLost = () => {};
  renderer.dispose();
  renderer.forceContextLoss?.();
  device?.destroy();
  renderer.domElement.remove();
}

export async function createModelRenderer(options, webglOnly = false) {
  if (!webglOnly && navigator.gpu) {
    let renderer;
    try {
      const { WebGPURenderer } = await import('three/webgpu');
      renderer = new WebGPURenderer(options);
      await renderer.init(); // Three also supports a WebGL 2 backend on adapter failure.
      return renderer;
    } catch {
      releaseRenderer(renderer);
    }
  }
  try { return new WebGLRenderer(options); }
  catch { throw Error('WebGPU 和 WebGL 2 均不可用，请启用图形加速或下载模型查看。'); }
}

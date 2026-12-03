import * as THREE from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { createModelRenderer, releaseRenderer, rendererName } from './model-renderer';
import { frameModel, lightModel } from './model-stage';

window.renderThumbnail = async () => {
  const manager = new THREE.LoadingManager();
  let failed = false;
  manager.onError = () => { failed = true; };
  const model = (await new GLTFLoader(manager).loadAsync('/model/main')).scene;
  if (failed) throw Error('Model dependency unavailable');
  const sphere = new THREE.Box3().setFromObject(model, true).getBoundingSphere(new THREE.Sphere());
  if (!(sphere.radius > 0 && Number.isFinite(sphere.radius))) throw Error('Empty model bounds');
  async function capture(webglOnly) {
    const renderer = await createModelRenderer({alpha:true, antialias:true, preserveDrawingBuffer:true}, webglOnly);
    try {
      renderer.setSize(384,384,false);
      const scene = new THREE.Scene(); lightModel(scene,renderer); scene.add(model);
      const camera = new THREE.PerspectiveCamera(38,1); frameModel(camera,sphere.center,sphere.radius);
      renderer.render(scene,camera);
      const url = renderer.domElement.toDataURL('image/webp',0.80);
      if (!url.startsWith('data:image/webp;base64,')) throw Error('WebP encoding unavailable');
      return url.split(',')[1];
    } catch (e) {
      if (!webglOnly && rendererName(renderer) === 'WebGPU') return capture(true);
      throw e;
    } finally { releaseRenderer(renderer); }
  }
  return capture(false);
};

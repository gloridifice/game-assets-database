import { useEffect, useRef, useState } from 'react';
import { BoxSelect, RotateCcw } from 'lucide-react';
import * as THREE from 'three';
import { createModelRenderer, releaseRenderer, rendererName } from './model-renderer';
import { frameModel, lightModel } from './model-stage';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';

export default function ModelPreview({url, compact = false}) {
  const host = useRef(null);
  const actions = useRef(null);
  const [message, setMessage] = useState('载入模型…');
  const [stats, setStats] = useState('');
  const [fallbackUrl, setFallbackUrl] = useState(null);
  const webglOnly = fallbackUrl === url;
  useEffect(() => {
    const element = host.current;
    const abort = new AbortController();
    let active = true, renderer, controls, observer, scene, animation, frame = 0, model;
    const geometries = new Set(), materials = new Set(), textures = new Set();
    function disposeObject(object) {
      object?.traverse(child => {
        if (child.geometry) geometries.add(child.geometry);
        const list = Array.isArray(child.material) ? child.material : [child.material];
        list.filter(Boolean).forEach(material => {
          materials.add(material);
          Object.values(material).filter(x => x?.isTexture).forEach(x => textures.add(x));
        });
      });
      for (const texture of textures) { texture.dispose(); texture.source?.data?.close?.(); }
      for (const material of materials) material.dispose();
      for (const geometry of geometries) geometry.dispose();
      textures.clear(); materials.clear(); geometries.clear();
    }
    async function load() {
      setMessage('载入模型…'); setStats('');
      renderer = await createModelRenderer({antialias:true, alpha:true}, webglOnly);
      if (!active) { releaseRenderer(renderer); return; }
      const backend = rendererName(renderer);
      if (backend === 'WebGPU') renderer.onDeviceLost = () => { if (active) setFallbackUrl(url); };
      renderer.domElement.setAttribute('aria-label', '模型预览 · ' + backend);
      renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
      element.appendChild(renderer.domElement);
      scene = new THREE.Scene();
      lightModel(scene, renderer);
      const camera = new THREE.PerspectiveCamera(38, 1, 0.01, 1000);
      controls = new OrbitControls(camera, renderer.domElement);
      const render = () => {
        try { renderer.render(scene, camera); }
        catch (e) {
          if (backend === 'WebGPU') setFallbackUrl(url);
          else throw e;
        }
      };
      controls.addEventListener('change', render);
      observer = new ResizeObserver(() => {
        const {width,height} = element.getBoundingClientRect();
        camera.aspect = Math.max(1,width)/Math.max(1,height);
        camera.updateProjectionMatrix(); renderer.setSize(width,height,false); render();
      });
      observer.observe(element);
      const result = await fetch(url, {signal:abort.signal});
      if (!result.ok) throw Error('模型文件不可用');
      const buffer = await result.arrayBuffer();
      if (!active) return;
      const manager = new THREE.LoadingManager();
      manager.setURLModifier(uri => {
        if (/^(data:|blob:)/i.test(uri)) return uri;
        throw Error('GLB 包含未嵌入的资源');
      });
      const gltf = await new GLTFLoader(manager).parseAsync(buffer,'');
      if (!active) {disposeObject(gltf.scene);return;}
      model = gltf.scene;
      scene.add(model);
      const bounds = new THREE.Box3().setFromObject(model);
      if (bounds.isEmpty()) throw Error('模型中没有可见几何体');
      const center = bounds.getCenter(new THREE.Vector3());
      const radius = Math.max(bounds.getBoundingSphere(new THREE.Sphere()).radius, 0.0001);
      const edges = new THREE.Box3Helper(bounds, 0xe0e0e0);
      edges.visible = false; scene.add(edges);
      const reset = () => {
        frameModel(camera, center, radius);
        controls.target.copy(center); controls.update(); render();
      };
      actions.current = {reset, bounds: () => { edges.visible = !edges.visible; render(); }};
      reset();
      let meshes = 0, triangles = 0;
      model.traverse(child => {
        if (child.isMesh) {
          meshes++;
          triangles += Math.floor((child.geometry.index?.count ?? child.geometry.attributes.position?.count ?? 0)/3);
        }
      });
      setStats(backend+' · '+meshes+' 个网格 · '+triangles.toLocaleString()+' 三角面'); setMessage('');
      if (gltf.animations.length) {
        animation = new THREE.AnimationMixer(model);
        animation.clipAction(gltf.animations[0]).play();
        let prior = performance.now();
        const tick = (time) => {animation.update((time-prior)/1000);prior=time;render();frame=requestAnimationFrame(tick);};
        frame=requestAnimationFrame(tick);
      }
    }
    load().catch(err => { if(active) setMessage('模型预览失败 · '+err.message); });
    return () => {
      active=false; abort.abort(); actions.current=null; cancelAnimationFrame(frame);
      observer?.disconnect(); controls?.dispose(); animation?.stopAllAction();
      disposeObject(scene); releaseRenderer(renderer);
    };
  },[url, webglOnly]);
  return <div className="model-stage">
    <div ref={host} style={{position:'absolute',inset:0}} />
    {message && <span role="status" style={{position:'absolute',inset:'45% 8px auto',textAlign:'center',fontSize:13}}>{message}</span>}
    {stats && !compact && <><small style={{position:'absolute',bottom:8,left:10,color:'inherit',pointerEvents:'none'}}>{stats}</small>
    <div style={{position:'absolute',top:8,right:8,display:'flex',gap:5}}>
      <button type="button" title="模型边界" aria-label="模型边界" onClick={()=>actions.current?.bounds()}><BoxSelect size={16}/></button>
      <button type="button" title="重置相机" aria-label="重置相机" onClick={()=>actions.current?.reset()}><RotateCcw size={16}/></button></div></>}
  </div>;
}

import * as THREE from 'three';

export function lightModel(scene, renderer) {
  renderer.setClearColor(0, 0);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.25;
  scene.add(new THREE.HemisphereLight(0xffffff, 0x939aa1, 2.2));
  const sun = new THREE.DirectionalLight(0xfff5df, 2.8);
  sun.position.set(3, 5, 4); scene.add(sun);
}

export function frameModel(camera, center, radius) {
  const distance = radius * 1.2 / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2)) / Math.min(1, camera.aspect || 1);
  camera.position.copy(center).add(new THREE.Vector3(1.15, 0.8, 1.45).normalize().multiplyScalar(distance));
  camera.near = radius / 1000; camera.far = radius * 1000;
  camera.lookAt(center); camera.updateProjectionMatrix();
}

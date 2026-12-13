// Orthographic product model. The material shader uses local coordinates for the
// etched detail and world normals for the studio lights, so highlights move as it turns.
import * as T from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';

const vertex = `
  varying vec3 p, n, world;
  void main() {
    p = position;
    n = normalize(mat3(modelMatrix) * normal);
    #ifdef USE_INSTANCING
      n = normalize(mat3(modelMatrix * instanceMatrix) * normal);
      world = (modelMatrix * instanceMatrix * vec4(position,1.)).xyz;
    #else
      world = (modelMatrix * vec4(position,1.)).xyz;
    #endif
    gl_Position = projectionMatrix * viewMatrix * vec4(world, 1.);
  }
`;

const fragment = `
  varying vec3 p, n, world;
  uniform float materialId, time;
  uniform sampler2D lettering;
  uniform vec3 eye;
  float ramp(float v, float center, float width) {
    float u = (v-center)/width;
    return exp(-u*u);
  }
  float stripe(float s, float spacing, float line) {
    float d = abs(mod(s + spacing*.5, spacing) - spacing*.5);
    float aa = max(.001, fwidth(s)*.65);
    return 1.-smoothstep(line-aa, line+aa, d);
  }
  void main() {
    vec3 N = normalize(n);
    vec3 R = reflect(-eye,N);
    float t = dot(world.xz, vec2(.72,-.52));
    float face = smoothstep(.98, .9999, N.y);
    float f = 1.-max(0.,dot(N,eye));
    float edges = pow(f,3.);
    float satin = .5+.5*sin(R.x*8.+R.y*4.+R.z*5.+t*.8);
    float key = ramp(R.x-R.z*.32+t*.12,-.45,.22);
    float strip = ramp(R.x+R.z*.4+t*.15,.86,.095);
    float soft = ramp(R.y, .58, .43);
    float highlight = .28*satin + .6*key + .84*strip + .35*soft;
    vec3 silver = vec3(.92,.96,1.);
    vec3 blue = vec3(.11,.37,1.);
    vec3 color = vec3(.038,.046,.067)+silver*(.17*highlight+edges*.28);
    float bevel = smoothstep(.025,.16,abs(N.y))*(1.-face);
    color += silver * bevel*(.07+.7*highlight);
    float grain = fract(sin(dot(floor(gl_FragCoord.xy),vec2(41.1,32.1)))*531.4)-.5;
    if(materialId<.5) {
      // Ceramic top with a machined chamfer and a silk-screened Floor mark.
      float spec = ramp(t+.55*world.z,-1.6,1.55);
      vec3 top = vec3(.047,.057,.077) + silver * (.24*spec+.056*satin);
      vec4 ink = texture2D(lettering, p.xz/3.98+.5);
      top = mix(top, pow(ink.rgb,vec3(.93)),ink.a);
      color = mix(color, top, face);
    } else if(materialId<1.5) {
      color *= .66;
      color += blue*.24*max(0.,N.y);
    } else if(materialId<2.5) {
      color = silver*(.11+.81*highlight+edges*.35+bevel*.24);
    } else if(materialId<3.5) {
      // Etched routing under the illuminated core.
      float d = max(abs(p.x),abs(p.z));
      float grid = max(stripe(p.x,.092,.002),stripe(p.z,.092,.002));
      float lines = stripe(d,.054,.004);
      float rim = ramp(d,1.91,.23);
      float beam = ramp(t,.98,.48)+ramp(t,-1.46,.35);
      float refracted = .45*satin+.5*strip +.1 +.2*key;
      vec3 cobalt = vec3(.032,.18,1.);
      color = vec3(.014,.045,.21)+cobalt*(refracted*.6 + .32*rim +.26*beam);
      color += face*(blue*.31*grid + silver*.35*lines*rim + ramp(d,1.7,.25)*blue*.48);
      color += face*vec3(.21,.63,1.)*ramp(d,1.90,.075);
      color += silver*(.56*bevel+.23*edges+.13*strip);
      color += (1.-face)*beam*vec3(.12,.31,.65);
    } else if(materialId<4.5) {
      color = vec3(.40,.79,1.) + vec3(.54,.25,.04)*(.5+.5*sin(t*2.+time*1.4));
    } else {
      float d = max(abs(p.x),abs(p.z));
      float tracks = max(stripe(p.x,.097,.004),stripe(p.z,.097,.004));
      color = .47*color+vec3(.02,.06,.18)*satin;
      color += face*(vec3(.018,.092,.32)*ramp(d,1.55,.49) + blue*.10*tracks);
      color += face*ramp(d,1.83,.055)*vec3(.055,.58,1.);
      color += blue*.33*bevel;
    }
    gl_FragColor = vec4(color + grain*.035,1.);
  }
`;

// Build one continuous rounded perimeter with a much smaller bevel in the vertical direction.
function plate(size: number, height: number, radius: number, bevel: number) {
  const vertices: number[] = [],
    normals: number[] = [],
    indices: number[] = [];
  const points = 4 * 17;
  for (let row = 0; row < 12; row++) {
    const a = (((row % 6) / 5 + (row < 6 ? -1 : 0)) * Math.PI) / 2;
    const y = Math.sign(row - 5.5) * (height / 2 - bevel) + Math.sin(a) * bevel;
    const r = radius - bevel + Math.cos(a) * bevel;
    for (let i = 0; i < points; i++) {
      const side = Math.floor(i / 17);
      const b = ((side + (i % 17) / 16) * Math.PI) / 2;
      const c = Math.cos(b),
        s = Math.sin(b);
      const edge = size / 2 - radius;
      vertices.push((side === 0 || side === 3 ? edge : -edge) + c * r, y, (side < 2 ? edge : -edge) + s * r);
      normals.push(c * Math.cos(a), Math.sin(a), s * Math.cos(a));
      const k = row * points + i,
        next = row * points + ((i + 1) % points);
      if (row) indices.push(k - points, k, next, next, next - points, k - points);
    }
  }
  for (let i = 1; i < points - 1; i++) {
    const offset = 11 * points;
    indices.push(0, i, i + 1, offset, offset + i + 1, offset + i);
  }
  const shape = new T.BufferGeometry();
  shape.setAttribute('position', new T.Float32BufferAttribute(vertices, 3));
  shape.setAttribute('normal', new T.Float32BufferAttribute(normals, 3));
  shape.setIndex(indices);
  return shape;
}

function printing() {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1536;
  const ctx = canvas.getContext('2d')!;
  ctx.scale(1.5, 1.5);
  ctx.strokeStyle = '#80879269';
  ctx.lineWidth = 1.4;
  ctx.beginPath();
  ctx.roundRect(25, 25, 974, 974, 51);
  ctx.stroke();
  ctx.fillStyle = '#b0b6bf';
  for (let i = 0; i < 51; i++) ctx.fillRect(155 + i * 14, 952, 1, i % 5 === 0 ? 14 : 6);
  for (let i = 0; i < 37; i++) ctx.fillRect(154 + i * 5, 72, 1 + ((i * 17) % 3), 32);
  ctx.font = 'bold 19px monospace';
  ctx.fillText('FLR  /  01', 757, 91);
  ctx.fillText('RUNTIME', 125, 907);
  for (const x of [78, 946])
    for (const y of [78, 946]) {
      ctx.fillStyle = '#090d12';
      ctx.beginPath();
      ctx.arc(x, y, 14, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
      ctx.strokeStyle = '#758197';
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.moveTo(x - 6, y + 6);
      ctx.lineTo(x + 6, y - 6);
      ctx.stroke();
    }
  // Same four interlocking boards as the console lockup.
  ctx.translate(512, 512);
  ctx.scale(4.4, 4.4);
  for (let i = 0; i < 4; i++) {
    ctx.fillStyle = '#f3f7ff';
    ctx.beginPath();
    ctx.roundRect(-40, -40, 49.5, 26.5, [10, 2.5, 2.5, 2.5]);
    ctx.fill();
    ctx.rotate(Math.PI / 2);
  }
  ctx.fillStyle = '#58e59f';
  ctx.beginPath();
  ctx.roundRect(-9.5, -9.5, 19, 19, 2.5);
  ctx.fill();
  const texture = new T.CanvasTexture(canvas);
  texture.flipY = false;
  texture.anisotropy = 4;
  return texture;
}

export type Controls = { open: boolean; angle: number; paused: boolean; moving: boolean };

export function createStack(canvas: HTMLCanvasElement, controls: Controls, onReady: () => void) {
  const renderer = new T.WebGLRenderer({
    canvas,
    alpha: true,
    antialias: true,
    powerPreference: 'low-power',
  });
  const scene = new T.Scene();
  const camera = new T.OrthographicCamera(-3.28, 3.28, 3.28, -3.28, 0.1, 50);
  camera.position.set(5.6, 6.25, 8.2);
  camera.lookAt(0, 0, 0);
  const root = new T.Group();
  scene.add(root);
  const layers = [new T.Group(), new T.Group(), new T.Group()];
  root.add(...layers);
  const ink = printing();
  const clock = { value: 0 };
  const materials = Array.from(
    { length: 6 },
    (_, materialId) =>
      new T.ShaderMaterial({
        vertexShader: vertex,
        fragmentShader: fragment,
        uniforms: {
          materialId: { value: materialId },
          time: clock,
          lettering: { value: ink },
          eye: { value: camera.position.clone().normalize() },
        },
      }),
  );
  const [top, base, chrome, glass, light, trim] = materials;
  const slab = (i: number, width: number, y: number, h: number, mat: T.Material, r = 0.235) => {
    const mesh = new T.Mesh(plate(width, h, r, Math.min(0.045, h * 0.42)), mat);
    mesh.position.y = y;
    layers[i].add(mesh);
  };
  // Runtime, services and data. Each stack is assembled from a separate set of parts.
  slab(0, 3.98, 0.09, 0.3, top);
  slab(0, 3.96, -0.069, 0.022, chrome);
  slab(0, 3.93, -0.124, 0.09, base);
  slab(0, 3.8, -0.184, 0.03, light);
  slab(0, 3.62, -0.23, 0.065, trim);
  slab(1, 3.94, 0.181, 0.075, glass);
  slab(1, 3.91, 0.132, 0.016, light);
  slab(1, 3.96, 0, 0.228, glass);
  slab(1, 3.925, -0.127, 0.022, light);
  slab(1, 3.9, -0.176, 0.072, glass);
  slab(1, 3.62, -0.222, 0.04, trim);
  slab(2, 3.68, 0.235, 0.035, trim);
  slab(2, 3.88, 0.167, 0.096, trim);
  slab(2, 3.96, 0.102, 0.036, chrome);
  slab(2, 4, 0.016, 0.135, base);
  slab(2, 3.79, -0.118, 0.155, trim);
  slab(2, 4, -0.26, 0.14, base);
  slab(2, 3.96, -0.339, 0.021, chrome);
  slab(2, 3.81, -0.39, 0.08, base);

  // Instanced vents and pins keep the number of draw calls independent of detail density.
  function rails(
    level: number,
    count: number,
    xyz: number[],
    size: number[],
    spacing: number,
    mat: T.Material,
  ) {
    const shape = new RoundedBoxGeometry(size[0], size[1], size[2], 1, 0.008);
    const parts = new T.InstancedMesh(shape, mat, count * 4);
    const obj = new T.Object3D();
    for (let side = 0; side < 4; side++)
      for (let i = 0; i < count; i++) {
        obj.rotation.y = (side * Math.PI) / 2;
        obj.position.set(xyz[0] + i * spacing, xyz[1], xyz[2]).applyEuler(obj.rotation);
        obj.updateMatrix();
        parts.setMatrixAt(side * count + i, obj.matrix);
      }
    layers[level].add(parts);
  }
  rails(2, 61, [-1.71, -0.12, 1.947], [0.024, 0.132, 0.084], 0.057, chrome);
  rails(2, 28, [-1.59, 0.226, 1.76], [0.08, 0.043, 0.24], 0.115, chrome);
  rails(0, 19, [-1.62, 0.082, 1.991], [0.035, 0.139, 0.012], 0.066, trim);
  rails(0, 3, [1.2, 0.09, 1.992], [0.128, 0.039, 0.016], 0.19, light);
  rails(1, 66, [-1.69, 0, 1.981], [0.008, 0.2, 0.008], 0.052, trim);
  let time = 0,
    yaw = 0,
    width = controls.open ? 1.45 : 0.55,
    frame = 0,
    last = 0,
    visible = false,
    ready = false;
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  function draw(now: number) {
    frame = 0;
    if (!visible) return;
    const animate = !reduced.matches && !controls.paused;
    const delta = Math.max(0, Math.min(0.09, (now - last) / 1000));
    const target = controls.open ? 1.45 : 0.55;
    if (animate && delta < 1 / 32 && !controls.moving) {
      wake();
      return;
    }
    last = now;
    if (animate && !controls.moving) time += delta;
    const ease = reduced.matches ? 1 : 1 - Math.exp(-delta * 10);
    width += (target - width) * ease;
    yaw += (controls.angle - yaw) * ease;
    clock.value = time;
    root.rotation.y = yaw + 0.165 * Math.sin(time * 0.59);
    root.position.y = 0.048 * Math.sin(time * 1.25);
    const gap = width + 0.112 * Math.sin(time * 1.3) * Math.max(0, width - 0.55);
    layers[0].position.y = gap + 0.065;
    layers[1].position.y = 0.065;
    layers[2].position.y = -gap + 0.065;
    renderer.render(scene, camera);
    if (!ready) {
      ready = true;
      onReady();
    }
    if (animate || Math.abs(width - target) > 0.001 || Math.abs(yaw - controls.angle) > 0.001) wake();
  }
  function wake() {
    if (!frame && visible) frame = requestAnimationFrame(draw);
  }
  const resize = new ResizeObserver(() => {
    const pixels = Math.min(
      1450,
      Math.round(canvas.clientWidth * Math.min(2, Math.max(1.5, devicePixelRatio))),
    );
    if (pixels > 0) renderer.setSize(pixels, pixels, false);
    wake();
  });
  const viewport = new IntersectionObserver(([e]) => {
    visible = e.isIntersecting;
    last = performance.now() - 40;
    wake();
  });
  viewport.observe(canvas);
  resize.observe(canvas);
  reduced.addEventListener('change', wake);
  return {
    wake,
    dispose() {
      cancelAnimationFrame(frame);
      viewport.disconnect();
      resize.disconnect();
      reduced.removeEventListener('change', wake);
      root.traverse((obj) => {
        if (obj instanceof T.Mesh) obj.geometry.dispose();
        if (obj instanceof T.InstancedMesh) obj.dispose();
      });
      for (const m of materials) m.dispose();
      ink.dispose();
      renderer.dispose();
    },
  };
}

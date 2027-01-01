// Browser ES module. Build the SDK with scripts/build-browser and serve the project over HTTP.
import {Compiler, Runtime} from "../out/browser/ffgpu.mjs";

const compiler = await Compiler.create();
const source = "draw(sphere(), rgb8(255, 114, 47))";
const ball = compiler.compile(source, {size:[640,360], target:"all"});
console.log(ball.manifest, ball.files); // No device is required for this step.

const gpu = await Runtime.create({compiler});
try {
  const op = await gpu.load(new URL("./affine.ff",import.meta.url));
  try {
    const x = new Float32Array([-3,-1,0,2,5]);
    console.log(await op.run({x})); // [0, 0, 1, 5, 11]
  } finally { op.destroy(); }

  const scene = await gpu.prepare(ball);
  try {
    const frame = await scene.run();
    console.log(frame.width, frame.height, frame.depth[180*640+320]);
    const gray = await gpu.run("gray(image)", {image:scene.draw()});
    console.log(gray.slice(0,4));
  } finally { scene.destroy(); }
} finally { gpu.destroy(); }

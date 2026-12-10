import type { Metadata } from 'next';
import { EarlyAccess } from '@/components/landing/early-access';
import { FeatureRequest } from '@/components/landing/feature-request';
import { Changelog, Footer, Products } from '@/components/landing/more';
import { Nav } from '@/components/landing/nav';
import { DevicesAndHow, Faq, Hero, Run, Safe } from '@/components/landing/sections';
import { Ways } from '@/components/landing/ways';
import '@/components/landing/landing.css';

export const metadata: Metadata = {
  title: { absolute: 'Floor · the floor your connected products stand on' },
  description:
    'Devices, telemetry, rules, firmware, users, a database and messages for every product you make. Hosted for you, or on your own server.',
};

// floord shows this at / to visitors who aren't signed in to the console.
export default function Landing() {
  return (
    <div className="f-lp">
      <Nav />
      <main className="f-frame">
        <Hero />
        <Ways />
        <DevicesAndHow />
        <Products />
        <Safe />
        <Run />
        <Changelog />
        <Faq />
        <EarlyAccess />
        <FeatureRequest />
        <Footer />
      </main>
      <div className="f-legal">
        <span>© 2026 Floor</span>
        <span>Open source · run it anywhere</span>
      </div>
    </div>
  );
}

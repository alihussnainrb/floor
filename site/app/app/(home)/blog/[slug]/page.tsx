import { notFound } from 'next/navigation';
import { ArrowLeft, ArrowRight, BookOpen } from 'lucide-react';
import { PostCover } from '@/components/landing/blog';
import { posts } from '@/lib/posts';
import { pageMeta } from '@/lib/seo';

export const dynamicParams = false;

export function generateStaticParams() {
  return posts.map(({ slug }) => ({ slug }));
}

function getPost(slug: string) {
  const post = posts.find((p) => p.slug === slug);
  if (!post) notFound();
  return post;
}

export async function generateMetadata({ params }: PageProps<'/blog/[slug]'>) {
  const { title, summary, cover, slug } = getPost((await params).slug);
  const meta = pageMeta({ title, description: summary, path: '/blog/' + slug, type: 'article' });
  const images = [{ url: '/blog/' + cover + '.webp', width: 1280, height: 720, alt: title }];
  return {
    ...meta,
    title: { absolute: title + ' · Floor Blog' },
    description: summary,
    openGraph: { ...meta.openGraph, images },
    twitter: { ...meta.twitter, images },
  };
}

export default async function Article({ params }: PageProps<'/blog/[slug]'>) {
  const post = getPost((await params).slug);
  const next = posts[(posts.indexOf(post) + 1) % posts.length];
  return (
    <main id="main" className="f-wrap f-post">
      <article>
        <header>
          <div className="f-post-top">
            <a href="/blog" className="f-link">
              <ArrowLeft size={16} /> Floor Blog
            </a>
            <span>/</span>
            <span className="f-post-topic">{post.topic}</span>
          </div>
          <h1 className="f-h2">{post.title}</h1>
          <p>{post.summary}</p>
        </header>
        <PostCover post={post} eager />
        <div className="f-article-body">
          {post.body}
          <a href={post.guide.href} className="f-link f-guide">
            <BookOpen size={18} />
            {post.guide.title}
            <ArrowRight size={16} />
          </a>
        </div>
      </article>
      <nav className="f-next-post" aria-label="Next article">
        <a href={'/blog/' + next.slug}>
          <PostCover post={next} />
          <div>
            <span className="f-post-topic">Read next</span>
            <h2>{next.title}</h2>
          </div>
          <ArrowRight size={21} />
        </a>
      </nav>
    </main>
  );
}
